export type AsrEngine = "whisper" | "giga_am";

export type ModelId =
  | "base"
  | "small"
  | "large_v3_turbo"
  | "podlodka_turbo_ru"
  | "large_v3"
  | "giga_am_v3_e2e_rnnt"
  | "giga_am_v3_e2e_ctc";

export type BackendMode = "auto" | "cpu" | "cuda" | "metal";
export type TranscriptionMode = "live" | "post_call";
export type WindowsEngineKind = "cpu" | "cuda";
export type AiProvider = "disabled" | "local" | "cloud";
export type AnalysisPreset = "auto" | "daily" | "one_on_one" | "client" | "interview";
export type ScreenCaptureMode = "off" | "manual" | "auto";
export type CaptureScope = "active_window" | "display";
export type ScreenshotTrigger = "auto" | "manual";
export type ScreenshotStatus = "promoted" | "filmstrip" | "dismissed";
export type RedactStyle = "pixelate" | "solid";

export interface ScreenshotInterval {
  start_ms: number;
  end_ms: number;
}

export type AnnotationItem =
  | {
      kind: "arrow";
      id: string;
      x1: number;
      y1: number;
      x2: number;
      y2: number;
      color: string;
      stroke_width: number;
    }
  | {
      kind: "rect";
      id: string;
      x: number;
      y: number;
      w: number;
      h: number;
      color: string;
      stroke_width: number;
    }
  | {
      kind: "pen";
      id: string;
      points: [number, number][];
      color: string;
      stroke_width: number;
    }
  | {
      kind: "highlight";
      id: string;
      points: [number, number][];
      color: string;
      stroke_width: number;
    }
  | {
      kind: "text";
      id: string;
      x: number;
      y: number;
      text: string;
      color: string;
      font_size: number;
    }
  | {
      kind: "redact";
      id: string;
      x: number;
      y: number;
      w: number;
      h: number;
      style: RedactStyle;
    };

export interface AnnotationsV1 {
  schema_version: 1;
  items: AnnotationItem[];
}

export interface ScreenshotEntry {
  id: string;
  timestamp_ms: number;
  end_timestamp_ms: number;
  intervals: ScreenshotInterval[];
  relative_path: string;
  filmstrip_path?: string | null;
  width: number;
  height: number;
  app_name?: string | null;
  window_title?: string | null;
  trigger: ScreenshotTrigger;
  status: ScreenshotStatus;
  score_bps: number;
  pinned: boolean;
  caption?: string | null;
  ocr_text?: string | null;
  linked_turn_index?: number | null;
  annotations: AnnotationsV1;
}

export interface ScreenCaptureSettings {
  mode: ScreenCaptureMode;
  scope: CaptureScope;
  max_dimension: number;
  excluded_apps: string[];
  disk_budget_mb: number;
  filmstrip_retention_days: number;
  ocr_enabled: boolean;
  auto_link_ai: boolean;
}

export const DEFAULT_EXCLUDED_APPS: readonly string[] = [
  "1Password",
  "Bitwarden",
  "KeePassXC",
  "Passwords",
  "Keychain Access",
  "Telegram",
  "Signal",
  "WhatsApp",
  "Messages",
  "Mail",
  "Voxi",
];

export const DEFAULT_SCREEN_CAPTURE_SETTINGS: ScreenCaptureSettings = {
  mode: "off",
  scope: "active_window",
  max_dimension: 1920,
  excluded_apps: [...DEFAULT_EXCLUDED_APPS],
  disk_budget_mb: 500,
  filmstrip_retention_days: 14,
  ocr_enabled: true,
  auto_link_ai: true,
};

export interface RecordingScreenStatus {
  mode: ScreenCaptureMode;
  paused: boolean;
  captured_count: number;
  excluded_app_active: boolean;
  last_capture_ms?: number | null;
  last_error?: string | null;
}
export type DesktopStage =
  | "ready"
  | "recording"
  | "processing"
  | "result_ready"
  | "error";
export type ResultPathKind =
  | "markdown"
  | "json"
  | "analysis_md"
  | "analysis_json"
  | "microphone"
  | "system"
  | "folder";

export interface AiProviderProfile {
  base_url: string;
  model: string;
  api_key: string;
  cached_models?: string[];
}

export interface LocalAiProbe {
  id: string;
  base_url: string;
  available: boolean;
  models: string[];
}

export interface AiSettings {
  provider: AiProvider;
  base_url: string;
  model: string;
  api_key: string;
  auto_analyze: boolean;
  auto_title?: boolean;
  analysis_preset?: AnalysisPreset;
  managed_gguf_path?: string | null;
  profiles?: Record<string, AiProviderProfile>;
  recent_models?: string[];
}

export const DEFAULT_AI_SETTINGS: AiSettings = {
  provider: "disabled",
  base_url: "http://127.0.0.1:11434/v1",
  model: "qwen3:8b",
  api_key: "",
  auto_analyze: false,
  auto_title: false,
  analysis_preset: "auto",
  managed_gguf_path: null,
  profiles: {},
  recent_models: [],
};

export interface AiConnectionCheck {
  ok: boolean;
  message: string;
  models: string[];
}

export interface StorageItem {
  id: string;
  kind: "model" | "engine" | "cache" | string;
  label: string;
  bytes: number;
  active: boolean;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  release_url: string;
  notes: string | null;
  error: string | null;
  download_url?: string | null;
  asset_name?: string | null;
  asset_size?: number | null;
  sha256_url?: string | null;
  can_auto_install?: boolean;
}

export interface AnalysisKeyPoint {
  timestamp_ms: number;
  label: string;
  detail: string;
}

export interface AnalysisActionItem {
  owner: string | null;
  task: string;
}

export interface AnalysisEntity {
  kind: string;
  name: string;
}

export type EntityKind = "project" | "person" | "company" | "topic";

export interface GraphEntityNode {
  id: number;
  kind: EntityKind | string;
  name: string;
  conversation_count: number;
}

export interface GraphConversationNode {
  conversation_id: string;
  title: string;
  created_at_ms: number;
  duration_ms: number;
  summary: string | null;
  has_analysis: boolean;
  entity_ids: number[];
}

export interface GraphConversationLink {
  source_id: string;
  target_id: string;
  relation: string;
  reason: string;
  weight: number;
}

export interface KnowledgeGraphView {
  entities: GraphEntityNode[];
  conversations: GraphConversationNode[];
  links: GraphConversationLink[];
}

export interface AnalysisV1 {
  schema_version: 1;
  conversation_id: string;
  generated_at_ms: number;
  model: string;
  title: string;
  summary: string;
  key_points: AnalysisKeyPoint[];
  action_items: AnalysisActionItem[];
  entities: AnalysisEntity[];
}

export interface ModelInfo {
  id: ModelId;
  engine: AsrEngine;
  name: string;
  sizeMb: number;
  summary: string;
  badge?: string;
}

export const ASR_MODELS: readonly ModelInfo[] = [
  {
    id: "base",
    engine: "whisper",
    name: "Base",
    sizeMb: 148,
    summary: "Быстрая, работает на любом CPU",
  },
  {
    id: "small",
    engine: "whisper",
    name: "Small",
    sizeMb: 488,
    summary: "Баланс скорости и точности",
  },
  {
    id: "large_v3_turbo",
    engine: "whisper",
    name: "Large v3 Turbo",
    sizeMb: 574,
    summary: "Быстрая мультиязычная (Metal / CUDA)",
  },
  {
    id: "podlodka_turbo_ru",
    engine: "whisper",
    name: "Podlodka Turbo RU",
    sizeMb: 834,
    summary: "Русский файн-тюн Large v3 Turbo",
    badge: "RU",
  },
  {
    id: "large_v3",
    engine: "whisper",
    name: "Large v3",
    sizeMb: 1031,
    summary: "Полная Whisper Large v3",
  },
  {
    id: "giga_am_v3_e2e_rnnt",
    engine: "giga_am",
    name: "GigaAM v3 RNN-T",
    sizeMb: 222,
    summary: "Сбер E2E RNN-T с пунктуацией (лучшая точность RU)",
    badge: "TOP",
  },
  {
    id: "giga_am_v3_e2e_ctc",
    engine: "giga_am",
    name: "GigaAM v3 CTC",
    sizeMb: 215,
    summary: "Сбер E2E CTC с пунктуацией (быстрая)",
    badge: "RU",
  },
];

export const WHISPER_MODELS: readonly ModelInfo[] = ASR_MODELS.filter(
  (m) => m.engine === "whisper",
);

export function modelsForEngine(engine: AsrEngine): ModelInfo[] {
  return ASR_MODELS.filter((m) => m.engine === engine);
}

export function defaultModelForEngine(engine: AsrEngine): ModelId {
  return engine === "giga_am" ? "giga_am_v3_e2e_rnnt" : "large_v3_turbo";
}

export interface TranscriptTurn {
  start_ms: number;
  end_ms: number;
  speaker: string;
  track: "microphone" | "system";
  text: string;
}

export interface DownloadProgress {
  item: string;
  received_bytes: number;
  total_bytes: number;
}

export interface PreflightIssue {
  id: string;
  fatal: boolean;
  message: string;
}

export interface EngineStatusView {
  platform: string;
  server_found: boolean;
  server_path: string | null;
  can_auto_download_engine: boolean;
  whisper_found: boolean;
  whisper_path: string | null;
  sherpa_found: boolean;
  sherpa_path: string | null;
  can_auto_download_sherpa: boolean;
  installed_models: ModelId[];
  active_model_installed: boolean;
  download_progress: DownloadProgress | null;
  preflight_issues: PreflightIssue[];
}

export interface LlamaCatalogModel {
  id: string;
  name: string;
  filename: string;
  url: string;
  size_mb: number;
  summary: string;
}

export interface InstalledGgufModel {
  name: string;
  path: string;
  size_bytes: number;
}

export interface LlamaStatusView {
  server_found: boolean;
  server_path: string | null;
  running: boolean;
  active_model_path: string | null;
  active_model_name: string | null;
  base_url: string | null;
  installed_models: InstalledGgufModel[];
  catalog: LlamaCatalogModel[];
  last_error: string | null;
}

export interface BatchProgressView {
  total: number;
  completed: number;
  failed: number;
  current_title: string;
}

export interface AppSettings {
  asr_engine: AsrEngine;
  model_id: ModelId;
  backend: BackendMode;
  language: string;
  transcription_mode: TranscriptionMode;
  custom_vocabulary: string[];
  custom_binary_path: string | null;
  custom_sherpa_path: string | null;
  ui_language: string;
  global_shortcut_enabled?: boolean;
  auto_check_updates?: boolean;
  auto_install_updates?: boolean;
  engine_models?: Partial<Record<AsrEngine, ModelId>>;
  ai: AiSettings;
  screen_capture?: ScreenCaptureSettings;
}

export interface RecordingStatusView {
  conversation_id: string;
  elapsed_ms: number;
  microphone_active: boolean;
  system_active: boolean;
  microphone_level: number;
  system_level: number;
  live_turns: TranscriptTurn[];
  screen_capture?: RecordingScreenStatus | null;
}

export interface ProcessingStatusView {
  conversation_id: string;
  stage_label: string;
  completed_segments: number;
  total_segments: number;
  percent: number;
}

export interface RecordingSummary {
  conversation_id: string;
  title: string;
  created_at_ms: number;
  duration_ms: number;
  status: string;
  storage_bytes: number;
  has_transcript: boolean;
  has_analysis: boolean;
  error_message: string | null;
}

export interface AudioTracksAvailability {
  microphone: boolean;
  system: boolean;
}

export interface RelatedRecordingSummary {
  conversation_id: string;
  title: string;
  created_at_ms: number;
  duration_ms: number;
  relation: string;
  reason: string;
}

export type SidebarView = "library" | "ask" | "graph";

export interface AskHistoryTurn {
  role: "user" | "assistant";
  content: string;
}

export interface AskCitation {
  conversation_id: string;
  title: string;
  timestamp_ms: number;
  quote: string;
}

export interface AskAnswer {
  answer: string;
  citations: AskCitation[];
  model: string;
}

export interface ObsidianExportResult {
  output_dir: string;
  exported_calls: number;
  exported_tasks: number;
}

export interface DesktopViewState {
  revision: number;
  stage: DesktopStage;
  engine: EngineStatusView;
  settings: AppSettings;
  recording: RecordingStatusView | null;
  processing: ProcessingStatusView | null;
  recordings: RecordingSummary[];
  selected_conversation_id: string | null;
  recording_title: string | null;
  turns: TranscriptTurn[];
  analysis: AnalysisV1 | null;
  screenshots?: ScreenshotEntry[];
  audio_base_url: string | null;
  audio_tracks: AudioTracksAvailability;
  related_recordings: RelatedRecordingSummary[];
  analyzing_conversation_id: string | null;
  analysis_stage?: string | null;
  batch_progress?: BatchProgressView | null;
  llama?: LlamaStatusView;
  error_message: string | null;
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
  if (relativePath.startsWith("data:")) return relativePath;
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
  const isGigaAm = view.settings.asr_engine === "giga_am";

  if (!view.engine.server_found) {
    if (isGigaAm) {
      return isEn ? "Setup GigaAM" : "Настроить GigaAM";
    }
    return isEn ? "Setup Whisper" : "Настроить Whisper";
  }
  if (!view.engine.active_model_installed) {
    return isEn ? "Download Model" : "Скачать модель";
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
      whisper_found: candidate.engine.whisper_found ?? candidate.engine.server_found,
      whisper_path: candidate.engine.whisper_path ?? candidate.engine.server_path,
      sherpa_found: candidate.engine.sherpa_found ?? false,
      sherpa_path: candidate.engine.sherpa_path ?? null,
      can_auto_download_sherpa: candidate.engine.can_auto_download_sherpa ?? true,
    },
    settings: {
      ...candidate.settings,
      asr_engine: candidate.settings.asr_engine ?? "whisper",
      custom_sherpa_path: candidate.settings.custom_sherpa_path ?? null,
      global_shortcut_enabled: candidate.settings.global_shortcut_enabled ?? true,
      auto_check_updates: candidate.settings.auto_check_updates ?? true,
      auto_install_updates: candidate.settings.auto_install_updates ?? false,
      engine_models: candidate.settings.engine_models ?? {},
      ai: {
        ...DEFAULT_AI_SETTINGS,
        ...(candidate.settings.ai ?? {}),
        profiles: candidate.settings.ai?.profiles ?? {},
        recent_models: candidate.settings.ai?.recent_models ?? [],
      },
      screen_capture: {
        ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
        ...(candidate.settings.screen_capture ?? {}),
        excluded_apps:
          candidate.settings.screen_capture?.excluded_apps ??
          DEFAULT_SCREEN_CAPTURE_SETTINGS.excluded_apps,
      },
    },
    recording: candidate.recording
      ? {
          ...candidate.recording,
          screen_capture: candidate.recording.screen_capture ?? null,
        }
      : null,
    analysis: candidate.analysis ?? null,
    screenshots: Array.isArray(candidate.screenshots) ? candidate.screenshots : [],
    audio_base_url: candidate.audio_base_url ?? null,
    audio_tracks: candidate.audio_tracks ?? { microphone: false, system: false },
    related_recordings: candidate.related_recordings ?? [],
    analyzing_conversation_id: candidate.analyzing_conversation_id ?? null,
    batch_progress: candidate.batch_progress ?? null,
    llama: candidate.llama,
  };
}
