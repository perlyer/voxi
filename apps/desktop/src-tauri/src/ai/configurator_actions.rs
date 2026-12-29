use crate::{
    ai_types::{
        default_ai_templates_for_lang, sanitize_template_filename, AiProjectRule, AiTemplate,
        ConfigAction,
    },
    settings_store::AppSettings,
};

fn slugify_id(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch == '-' || ch == '_' || ch.is_whitespace())
            && !out.ends_with('_')
            && !out.is_empty()
        {
            out.push('_');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed
    }
}

pub fn apply_config_actions(
    current: &AppSettings,
    actions: &[ConfigAction],
) -> (AppSettings, Vec<String>) {
    use voxi_screen_capture::{CaptureScope, ScreenCaptureMode};

    let mut next = current.clone();
    if next.ai.templates.is_empty() {
        next.ai.templates = default_ai_templates_for_lang(&next.ui_language);
    }
    let mut is_en = next.ui_language.eq_ignore_ascii_case("en");
    let mut changes = Vec::new();

    for action in actions {
        match action {
            ConfigAction::UpsertTemplate {
                id,
                name,
                filename,
                prompt,
                run_by_default,
            } => {
                let clean_name = name.trim();
                if clean_name.is_empty() {
                    continue;
                }
                let tpl_id = id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| slugify_id(clean_name, "template"));
                let fname =
                    sanitize_template_filename(filename.as_deref().unwrap_or(clean_name), &tpl_id);
                if let Some(existing) = next.ai.templates.iter_mut().find(|t| t.id == tpl_id) {
                    existing.name = clean_name.to_owned();
                    existing.filename = fname.clone();
                    if !prompt.trim().is_empty() {
                        existing.prompt = prompt.trim().to_owned();
                    }
                    if let Some(def) = run_by_default {
                        existing.run_by_default = *def;
                    }
                    changes.push(if is_en {
                        format!("Updated template \"{clean_name}\" ({fname})")
                    } else {
                        format!("Обновлён шаблон «{clean_name}» ({fname})")
                    });
                } else {
                    if prompt.trim().is_empty() {
                        continue;
                    }
                    next.ai.templates.push(AiTemplate {
                        id: tpl_id,
                        name: clean_name.to_owned(),
                        filename: fname.clone(),
                        prompt: prompt.trim().to_owned(),
                        run_by_default: run_by_default.unwrap_or(false),
                    });
                    changes.push(if is_en {
                        format!("Added template \"{clean_name}\" ({fname})")
                    } else {
                        format!("Добавлен шаблон «{clean_name}» ({fname})")
                    });
                }
            }
            ConfigAction::DeleteTemplate { id } => {
                if next.ai.templates.len() > 1 {
                    let before = next.ai.templates.len();
                    next.ai.templates.retain(|t| t.id != *id);
                    if next.ai.templates.len() < before {
                        changes.push(if is_en {
                            format!("Deleted template \"{id}\"")
                        } else {
                            format!("Удалён шаблон «{id}»")
                        });
                    }
                }
            }
            ConfigAction::UpsertProjectRule {
                id,
                name,
                enabled,
                match_keywords,
                template_ids,
                export_folder,
                auto_export,
            } => {
                let clean_name = name.trim();
                if clean_name.is_empty() {
                    continue;
                }
                let rule_id = id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| slugify_id(clean_name, "project"));
                let clean_keywords: Vec<String> = match_keywords
                    .iter()
                    .map(|k| k.trim().to_owned())
                    .filter(|k| !k.is_empty())
                    .collect();
                let valid_tpl_ids: Vec<String> = template_ids
                    .iter()
                    .filter(|tid| next.ai.templates.iter().any(|t| &t.id == *tid))
                    .cloned()
                    .collect();
                let resolved_tpls = if valid_tpl_ids.is_empty() {
                    next.ai
                        .templates
                        .iter()
                        .filter(|t| t.run_by_default)
                        .map(|t| t.id.clone())
                        .collect()
                } else {
                    valid_tpl_ids
                };
                let folder = export_folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let rule = AiProjectRule {
                    id: rule_id.clone(),
                    name: clean_name.to_owned(),
                    enabled: enabled.unwrap_or(true),
                    match_keywords: clean_keywords.clone(),
                    template_ids: resolved_tpls.clone(),
                    export_folder: folder.clone(),
                    auto_export: auto_export.unwrap_or(folder.is_some()),
                };
                let existed = next
                    .ai
                    .project_rules
                    .iter_mut()
                    .find(|r| r.id == rule_id)
                    .map(|existing| *existing = rule)
                    .is_some();
                if !existed {
                    next.ai.project_rules.push(AiProjectRule {
                        id: rule_id,
                        name: clean_name.to_owned(),
                        enabled: enabled.unwrap_or(true),
                        match_keywords: clean_keywords.clone(),
                        template_ids: resolved_tpls.clone(),
                        export_folder: folder.clone(),
                        auto_export: auto_export.unwrap_or(folder.is_some()),
                    });
                }
                let folder_part = folder
                    .as_deref()
                    .map(|f| format!(" → {f}"))
                    .unwrap_or_default();
                changes.push(if is_en {
                    format!(
                        "{} rule \"{clean_name}\" (keywords: {}; templates: {}){folder_part}",
                        if existed { "Updated" } else { "Created" },
                        clean_keywords.join(", "),
                        resolved_tpls.join(", ")
                    )
                } else {
                    format!(
                        "{} правило «{clean_name}» (ключи: {}; шаблоны: {}){folder_part}",
                        if existed {
                            "Обновлено"
                        } else {
                            "Создано"
                        },
                        clean_keywords.join(", "),
                        resolved_tpls.join(", ")
                    )
                });
            }
            ConfigAction::DeleteProjectRule { id } => {
                let before = next.ai.project_rules.len();
                next.ai.project_rules.retain(|r| r.id != *id);
                if next.ai.project_rules.len() < before {
                    changes.push(if is_en {
                        format!("Deleted project rule \"{id}\"")
                    } else {
                        format!("Удалено правило проекта «{id}»")
                    });
                }
            }
            ConfigAction::SetGeneral {
                audio_feedback_enabled,
                autostart_enabled,
                start_hidden,
                retention_days,
                clear_retention,
                ui_language,
            } => {
                if let Some(v) = audio_feedback_enabled {
                    next.audio_feedback_enabled = *v;
                    changes.push(if is_en {
                        format!("Recording sounds: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Звуки записи: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = autostart_enabled {
                    next.autostart_enabled = *v;
                    changes.push(if is_en {
                        format!("Autostart: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автозапуск: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = start_hidden {
                    next.start_hidden = *v;
                    changes.push(if is_en {
                        format!("Start hidden: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Запуск свёрнутым: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if *clear_retention == Some(true) || *retention_days == Some(0) {
                    next.retention_days = None;
                    changes.push(if is_en {
                        "Recording auto-cleanup disabled".to_owned()
                    } else {
                        "Автоочистка записей отключена".to_owned()
                    });
                } else if let Some(days) = retention_days {
                    let clamped = (*days).clamp(1, 3650);
                    next.retention_days = Some(clamped);
                    changes.push(if is_en {
                        format!("Recording auto-cleanup: {clamped} d.")
                    } else {
                        format!("Автоочистка записей: {clamped} дн.")
                    });
                }
                if let Some(lang) = ui_language.as_deref() {
                    if lang == "ru" || lang == "en" {
                        next.ui_language = lang.to_owned();
                        is_en = lang.eq_ignore_ascii_case("en");
                        changes.push(if is_en {
                            format!("Interface language: {lang}")
                        } else {
                            format!("Язык интерфейса: {lang}")
                        });
                    }
                }
            }
            ConfigAction::SetSpeech {
                remove_filler_words,
                model_unload_timeout_secs,
                language,
                add_vocabulary,
                remove_vocabulary,
            } => {
                if let Some(v) = remove_filler_words {
                    next.remove_filler_words = *v;
                    changes.push(if is_en {
                        format!("Filler removal: {}", if *v { "on" } else { "off" })
                    } else {
                        format!(
                            "Удаление слов-паразитов: {}",
                            if *v { "вкл" } else { "выкл" }
                        )
                    });
                }
                if let Some(secs) = model_unload_timeout_secs {
                    next.model_unload_timeout_secs = *secs;
                    changes.push(if is_en {
                        format!("Auto-unload model from RAM: {secs}s")
                    } else {
                        format!("Автовыгрузка модели из RAM: {secs} сек.")
                    });
                }
                if let Some(lang) = language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    next.language = lang.to_owned();
                    changes.push(if is_en {
                        format!("Transcription language: {lang}")
                    } else {
                        format!("Язык распознавания: {lang}")
                    });
                }
                if let Some(words) = add_vocabulary {
                    let mut added = Vec::new();
                    for w in words {
                        let clean = w.trim();
                        if !clean.is_empty()
                            && !next
                                .custom_vocabulary
                                .iter()
                                .any(|e| e.eq_ignore_ascii_case(clean))
                        {
                            next.custom_vocabulary.push(clean.to_owned());
                            added.push(clean.to_owned());
                        }
                    }
                    if !added.is_empty() {
                        changes.push(if is_en {
                            format!("Vocabulary: +{}", added.join(", "))
                        } else {
                            format!("Словарь: +{}", added.join(", "))
                        });
                    }
                }
                if let Some(words) = remove_vocabulary {
                    let before = next.custom_vocabulary.len();
                    next.custom_vocabulary
                        .retain(|e| !words.iter().any(|w| w.trim().eq_ignore_ascii_case(e)));
                    if next.custom_vocabulary.len() < before {
                        let removed = before - next.custom_vocabulary.len();
                        changes.push(if is_en {
                            format!("Vocabulary: removed {removed}")
                        } else {
                            format!("Словарь: удалено {removed}")
                        });
                    }
                }
            }
            ConfigAction::SetScreen {
                mode,
                scope,
                max_dimension,
                ocr_enabled,
                auto_link_ai,
                add_excluded_apps,
                remove_excluded_apps,
            } => {
                if let Some(m) = mode.as_deref() {
                    let parsed = match m {
                        "off" => Some(ScreenCaptureMode::Off),
                        "manual" => Some(ScreenCaptureMode::Manual),
                        "auto" => Some(ScreenCaptureMode::Auto),
                        _ => None,
                    };
                    if let Some(pm) = parsed {
                        next.screen_capture.mode = pm;
                        changes.push(if is_en {
                            format!("Screen capture: {m}")
                        } else {
                            format!("Захват экрана: {m}")
                        });
                    }
                }
                if let Some(sc) = scope.as_deref() {
                    let parsed = match sc {
                        "active_window" => Some(CaptureScope::ActiveWindow),
                        "display" => Some(CaptureScope::Display),
                        _ => None,
                    };
                    if let Some(ps) = parsed {
                        next.screen_capture.scope = ps;
                        changes.push(if is_en {
                            format!("Capture scope: {sc}")
                        } else {
                            format!("Область экрана: {sc}")
                        });
                    }
                }
                if let Some(dim) = max_dimension {
                    if matches!(*dim, 1920 | 2560 | 3840) {
                        next.screen_capture.max_dimension = *dim;
                        changes.push(if is_en {
                            format!("Screenshot resolution: {dim}px")
                        } else {
                            format!("Разрешение скриншотов: {dim}px")
                        });
                    }
                }
                if let Some(v) = ocr_enabled {
                    next.screen_capture.ocr_enabled = *v;
                    changes.push(format!(
                        "OCR: {}",
                        if *v {
                            if is_en {
                                "on"
                            } else {
                                "вкл"
                            }
                        } else if is_en {
                            "off"
                        } else {
                            "выкл"
                        }
                    ));
                }
                if let Some(v) = auto_link_ai {
                    next.screen_capture.auto_link_ai = *v;
                    changes.push(if is_en {
                        format!("Screen context in AI: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Контекст экрана в ИИ: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(apps) = add_excluded_apps {
                    let mut added = Vec::new();
                    for a in apps {
                        let clean = a.trim();
                        if !clean.is_empty()
                            && !next
                                .screen_capture
                                .excluded_apps
                                .iter()
                                .any(|e| e.eq_ignore_ascii_case(clean))
                        {
                            next.screen_capture.excluded_apps.push(clean.to_owned());
                            added.push(clean.to_owned());
                        }
                    }
                    if !added.is_empty() {
                        changes.push(if is_en {
                            format!("Excluded apps: +{}", added.join(", "))
                        } else {
                            format!("Исключённые приложения: +{}", added.join(", "))
                        });
                    }
                }
                if let Some(apps) = remove_excluded_apps {
                    let before = next.screen_capture.excluded_apps.len();
                    next.screen_capture
                        .excluded_apps
                        .retain(|e| !apps.iter().any(|a| a.trim().eq_ignore_ascii_case(e)));
                    if next.screen_capture.excluded_apps.len() < before {
                        let removed = before - next.screen_capture.excluded_apps.len();
                        changes.push(if is_en {
                            format!("Excluded apps: removed {removed}")
                        } else {
                            format!("Исключённые приложения: удалено {removed}")
                        });
                    }
                }
            }
            ConfigAction::SetAi {
                auto_analyze,
                auto_title,
                export_folder,
                auto_export_notes,
            } => {
                if let Some(v) = auto_analyze {
                    next.ai.auto_analyze = *v;
                    changes.push(if is_en {
                        format!("Auto AI analysis: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Авто-разбор ИИ: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = auto_title {
                    next.ai.auto_title = *v;
                    changes.push(if is_en {
                        format!("Auto-title: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автозаголовок: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(folder) = export_folder.as_deref().map(str::trim) {
                    if folder.is_empty() {
                        next.ai.export_folder = None;
                        changes.push(if is_en {
                            "Default export folder cleared".to_owned()
                        } else {
                            "Папка экспорта по умолчанию очищена".to_owned()
                        });
                    } else {
                        next.ai.export_folder = Some(folder.to_owned());
                        changes.push(if is_en {
                            format!("Export folder: {folder}")
                        } else {
                            format!("Папка экспорта: {folder}")
                        });
                    }
                }
                if let Some(v) = auto_export_notes {
                    next.ai.auto_export_notes = *v;
                    changes.push(if is_en {
                        format!("Auto-export .md: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автоэкспорт .md: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
            }
        }
    }

    (next, changes)
}
