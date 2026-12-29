import {
  ASR_MODELS,
  DEFAULT_AI_SETTINGS,
  DEFAULT_DIARIZATION_SETTINGS,
  DEFAULT_EXCLUDED_APPS,
  DEFAULT_SHORTCUTS_SETTINGS,
  defaultAiTemplatesForLang,
  defaultScreenCaptureSettings,
} from "./catalog";
import type { DesktopViewState } from "./types";

export function formatShortcutKeys(raw: string, isMac: boolean): string[] {
  return raw
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      switch (part.toLowerCase()) {
        case "cmdorctrl":
        case "cmd":
        case "command":
        case "super":
        case "meta":
          return isMac ? "⌘" : "Ctrl";
        case "ctrl":
        case "control":
          return isMac ? "⌃" : "Ctrl";
        case "alt":
        case "option":
          return isMac ? "⌥" : "Alt";
        case "shift":
          return isMac ? "⇧" : "Shift";
        default:
          return part.length === 1 ? part.toUpperCase() : part;
      }
    });
}

export function audioTrackUrl(
  audioBaseUrl: string | null,
  conversationId: string,
  track: "microphone" | "system",
): string | undefined {
  if (!audioBaseUrl) return undefined;
  const trimmed = audioBaseUrl.replace(/\/+$/, "");
  return `${trimmed}/${encodeURIComponent(conversationId)}/${track}.wav`;
}

export function screenshotImageUrl(
  audioBaseUrl: string | null,
  conversationId: string,
  relativePath: string,
): string | undefined {
  if (!relativePath) return undefined;
  if (relativePath.startsWith("data:")) {
    return /^data:image\/(?:png|jpeg|webp|svg\+xml);/i.test(relativePath)
      ? relativePath
      : undefined;
  }
  if (!audioBaseUrl) return undefined;
  const trimmed = audioBaseUrl.replace(/\/+$/, "");
  const safeRel = relativePath
    .split("/")
    .filter((seg) => seg && seg !== "." && seg !== "..")
    .map(encodeURIComponent)
    .join("/");
  if (!safeRel) return undefined;
  return `${trimmed}/${encodeURIComponent(conversationId)}/${safeRel}`;
}

export function formatMmSs(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1_000));
  const hours = Math.floor(totalSeconds / 3_600);
  const minutes = Math.floor((totalSeconds % 3_600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) {
    return `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
  }
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export function formatStorageSize(bytes: number, lang = "ru"): string {
  const units =
    lang === "en" ? ["B", "KB", "MB", "GB"] : ["Б", "КБ", "МБ", "ГБ"];
  if (bytes < 1024) {
    return `${bytes} ${units[0]}`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${Math.round(kb)} ${units[1]}`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(1)} ${units[2]}`;
  }
  return `${(mb / 1024).toFixed(2)} ${units[3]}`;
}

export function formatRecordingDateTime(unixMs: number, lang = "ru"): string {
  const date = new Date(unixMs);
  if (lang === "en") {
    return date.toLocaleString("en-US", {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    });
  }
  return date.toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function engineBadgeLabel(view: DesktopViewState): string {
  const isEn = view.settings.ui_language === "en";
  const engine = view.settings.asr_engine ?? "universal";
  const isGigaAm = engine === "giga_am";
  const isUniversal = engine === "universal";

  if (!isActiveEngineFound(view)) {
    if (isGigaAm) {
      return isEn ? "Setup GigaAM" : "Настроить GigaAM";
    }
    return isEn ? "Setup Whisper" : "Настроить Whisper";
  }
  if (!view.engine.active_model_installed) {
    return isEn ? "Download Model" : "Скачать модель";
  }

  if (isUniversal && view.settings.custom_gguf_model_path) {
    const fileName =
      view.settings.custom_gguf_model_path.split(/[\\/]/).pop() ?? "Custom GGUF";
    return `GGUF · ${fileName.replace(/\.gguf$/i, "")}`;
  }

  const model = ASR_MODELS.find((m) => m.id === view.settings.model_id);
  if (isGigaAm) {
    const shortName = model?.name.replace(/^GigaAM\s*/i, "") ?? "v3";
    return `GigaAM · ${shortName}`;
  }

  const backend =
    view.settings.backend === "auto"
      ? view.engine.platform === "macos"
        ? "Metal"
        : "Auto"
      : view.settings.backend.toUpperCase();
  return `${backend} · ${model?.name ?? view.settings.model_id}`;
}

export function parseDesktopViewState(raw: unknown): DesktopViewState | null {
  if (typeof raw !== "object" || raw === null) {
    return null;
  }
  const candidate = raw as Partial<DesktopViewState>;
  if (
    typeof candidate.revision !== "number" ||
    typeof candidate.stage !== "string" ||
    typeof candidate.engine !== "object" ||
    candidate.engine === null ||
    typeof candidate.settings !== "object" ||
    candidate.settings === null ||
    !Array.isArray(candidate.recordings) ||
    !Array.isArray(candidate.turns)
  ) {
    return null;
  }
  return {
    ...(candidate as DesktopViewState),
    engine: {
      ...candidate.engine,
      universal_found: candidate.engine.universal_found ?? true,
      apple_intelligence_available: candidate.engine.apple_intelligence_available ?? false,
      whisper_found: candidate.engine.whisper_found ?? candidate.engine.server_found,
      whisper_path: candidate.engine.whisper_path ?? candidate.engine.server_path,
      sherpa_found: candidate.engine.sherpa_found ?? false,
      sherpa_path: candidate.engine.sherpa_path ?? null,
      can_auto_download_sherpa: candidate.engine.can_auto_download_sherpa ?? true,
      sherpa_diarizer_found: candidate.engine.sherpa_diarizer_found ?? false,
      installed_diarization_models: Array.isArray(
        candidate.engine.installed_diarization_models,
      )
        ? candidate.engine.installed_diarization_models
        : [],
    },
    settings: {
      ...candidate.settings,
      asr_engine: candidate.settings.asr_engine ?? "universal",
      custom_sherpa_path: candidate.settings.custom_sherpa_path ?? null,
      custom_gguf_model_path: candidate.settings.custom_gguf_model_path ?? null,
      model_unload_timeout_secs: candidate.settings.model_unload_timeout_secs ?? 300,
      remove_filler_words: candidate.settings.remove_filler_words ?? false,
      preferred_microphone: candidate.settings.preferred_microphone ?? null,
      clamshell_microphone: candidate.settings.clamshell_microphone ?? null,
      global_shortcut_enabled: candidate.settings.global_shortcut_enabled ?? true,
      shortcuts: {
        ...DEFAULT_SHORTCUTS_SETTINGS,
        ...(candidate.settings.shortcuts ?? {}),
      },
      autostart_enabled: candidate.settings.autostart_enabled ?? false,
      start_hidden: candidate.settings.start_hidden ?? false,
      audio_feedback_enabled: candidate.settings.audio_feedback_enabled ?? true,
      retention_days: candidate.settings.retention_days ?? null,
      show_whats_new_on_update: candidate.settings.show_whats_new_on_update ?? true,
      last_seen_version: candidate.settings.last_seen_version ?? null,
      post_transcription_hook_enabled: candidate.settings.post_transcription_hook_enabled ?? false,
      post_transcription_hook_path: candidate.settings.post_transcription_hook_path ?? null,
      auto_check_updates: candidate.settings.auto_check_updates ?? true,
      auto_install_updates: candidate.settings.auto_install_updates ?? false,
      deduplicate_echo: candidate.settings.deduplicate_echo ?? true,
      echo_cancellation_dsp: candidate.settings.echo_cancellation_dsp ?? false,
      call_detection_enabled: candidate.settings.call_detection_enabled ?? true,
      call_detection_auto_start: candidate.settings.call_detection_auto_start ?? false,
      call_detection_ignored_apps: Array.isArray(candidate.settings.call_detection_ignored_apps)
        ? candidate.settings.call_detection_ignored_apps
        : [],
      silence_auto_stop_minutes: candidate.settings.silence_auto_stop_minutes ?? 0,
      tray_memory_saver: candidate.settings.tray_memory_saver ?? false,
      dictation_enabled: candidate.settings.dictation_enabled ?? true,
      dictation_ai_polish: candidate.settings.dictation_ai_polish ?? false,
      dictation_auto_paste: candidate.settings.dictation_auto_paste ?? true,
      dictation_hud_position:
        candidate.settings.dictation_hud_position === "top" ? "top" : "bottom",
      diarize_other_track: candidate.settings.diarize_other_track ?? false,
      diarization_max_speakers: candidate.settings.diarization_max_speakers ?? 4,
      custom_diarization_dir: candidate.settings.custom_diarization_dir ?? null,
      diarization: {
        ...DEFAULT_DIARIZATION_SETTINGS,
        enabled:
          candidate.settings.diarization?.enabled ??
          candidate.settings.diarize_other_track ??
          DEFAULT_DIARIZATION_SETTINGS.enabled,
        max_speakers:
          candidate.settings.diarization?.max_speakers ??
          candidate.settings.diarization_max_speakers ??
          DEFAULT_DIARIZATION_SETTINGS.max_speakers,
        custom_dir:
          candidate.settings.diarization?.custom_dir ??
          candidate.settings.custom_diarization_dir ??
          DEFAULT_DIARIZATION_SETTINGS.custom_dir,
        ...(candidate.settings.diarization ?? {}),
      },
      calendar: {
        enabled: candidate.settings.calendar?.enabled ?? false,
        use_macos_eventkit: candidate.settings.calendar?.use_macos_eventkit ?? true,
        selected_calendars: Array.isArray(candidate.settings.calendar?.selected_calendars)
          ? candidate.settings.calendar.selected_calendars
          : [],
        ics_sources: Array.isArray(candidate.settings.calendar?.ics_sources)
          ? candidate.settings.calendar.ics_sources
          : [],
        auto_brief_enabled: candidate.settings.calendar?.auto_brief_enabled ?? false,
        auto_brief_minutes_before: candidate.settings.calendar?.auto_brief_minutes_before ?? 30,
      },
      webhooks: Array.isArray(candidate.settings.webhooks)
        ? candidate.settings.webhooks
        : [],
      engine_models: candidate.settings.engine_models ?? {},
      ai: {
        ...DEFAULT_AI_SETTINGS,
        ...(candidate.settings.ai ?? {}),
        profiles: candidate.settings.ai?.profiles ?? {},
        recent_models: candidate.settings.ai?.recent_models ?? [],
        templates:
          Array.isArray(candidate.settings.ai?.templates) &&
          candidate.settings.ai.templates.length > 0
            ? candidate.settings.ai.templates
            : defaultAiTemplatesForLang(candidate.settings.ui_language).map((t) => ({
                ...t,
              })),
        project_rules: Array.isArray(candidate.settings.ai?.project_rules)
          ? candidate.settings.ai.project_rules
          : [],
        export_folder: candidate.settings.ai?.export_folder ?? null,
        auto_export_notes: candidate.settings.ai?.auto_export_notes ?? false,
      },
      screen_capture: {
        ...defaultScreenCaptureSettings(candidate.engine.platform),
        ...(candidate.settings.screen_capture ?? {}),
        excluded_apps:
          candidate.settings.screen_capture?.excluded_apps ??
          [...DEFAULT_EXCLUDED_APPS],
      },
    },
    recording: candidate.recording
      ? {
          ...candidate.recording,
          live_memo:
            typeof candidate.recording.live_memo === "string"
              ? candidate.recording.live_memo
              : "",
          screen_capture: candidate.recording.screen_capture ?? null,
        }
      : null,
    analysis: candidate.analysis ?? null,
    notes: Array.isArray(candidate.notes) ? candidate.notes : [],
    user_notes: typeof candidate.user_notes === "string" ? candidate.user_notes : "",
    project_id: candidate.project_id ?? null,
    attendees: Array.isArray(candidate.attendees) ? candidate.attendees : [],
    screenshots: Array.isArray(candidate.screenshots) ? candidate.screenshots : [],
    audio_base_url: candidate.audio_base_url ?? null,
    audio_tracks: candidate.audio_tracks ?? { microphone: false, system: false },
    analyzing_conversation_id: candidate.analyzing_conversation_id ?? null,
    batch_progress: candidate.batch_progress ?? null,
    llama: candidate.llama,
  };
}

export function isActiveEngineFound(view: DesktopViewState): boolean {
  const engine = view.settings.asr_engine ?? "universal";
  if (engine === "universal") {
    return view.engine.universal_found ?? true;
  }
  if (engine === "giga_am") {
    return view.engine.sherpa_found;
  }
  return view.engine.server_found;
}

export function isActiveEngineReady(view: DesktopViewState): boolean {
  return isActiveEngineFound(view) && view.engine.active_model_installed;
}
