declare const __APP_VERSION__: string;

export const APP_VERSION: string =
  typeof __APP_VERSION__ === "string" && __APP_VERSION__.trim().length > 0
    ? __APP_VERSION__
    : "0.5.3";

export type AsrEngine = "universal" | "whisper" | "giga_am";

export type ModelId =
  | "parakeet_tdt_v3"
  | "parakeet_ultra"
  | "giga_am_v4_rnnt_gguf"
  | "giga_am_v3_rnnt_gguf"
  | "giga_am_v3_ctc_gguf"
  | "qwen3_asr_0_6b"
  | "qwen3_asr_1_7b"
  | "canary_1b_v2"
  | "whisper_small_gguf"
  | "whisper_medium_gguf"
  | "whisper_large_v3_turbo_gguf"
  | "cohere_transcribe_2_nano"
  | "cohere_transcribe_2"
  | "sense_voice_small"
  | "moonshine_base"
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
export type AiProvider = "disabled" | "local" | "cloud" | "apple_intelligence";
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
  verified?: boolean;
}

export interface LocalAiProbe {
  id: string;
  base_url: string;
  available: boolean;
  models: string[];
}

export interface AiTemplate {
  id: string;
  name: string;
  filename: string;
  prompt: string;
  run_by_default: boolean;
}

export interface AiProjectRule {
  id: string;
  name: string;
  enabled: boolean;
  match_keywords: string[];
  template_ids: string[];
  export_folder?: string | null;
  auto_export: boolean;
}

export interface AiConfigProposal {
  summary: string;
  changes: string[];
  actions: unknown[];
  next_settings: AppSettings;
}

export interface AnalysisNoteV1 {
  id: string;
  template_id?: string | null;
  title: string;
  filename: string;
  model: string;
  generated_at_ms: number;
  prompt_used: string;
  markdown: string;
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
  templates?: AiTemplate[];
  project_rules?: AiProjectRule[];
  export_folder?: string | null;
  auto_export_notes?: boolean;
}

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

export interface AudioInputDevice {
  id: string;
  name: string;
  is_default: boolean;
  is_bluetooth: boolean;
}

export interface ShortcutsSettings {
  toggle_recording: string;
  quick_screenshot: string;
  quick_annotate: string;
  toggle_screen_pause: string;
  toggle_dictation: string;
}

export interface CalendarAttendee {
  name: string;
  email?: string | null;
}

export interface CalendarIcsSource {
  id: string;
  name: string;
  url_or_path: string;
  enabled: boolean;
}

export interface CalendarSettings {
  enabled: boolean;
  use_macos_eventkit: boolean;
  selected_calendars: string[];
  ics_sources: CalendarIcsSource[];
  auto_brief_enabled: boolean;
  auto_brief_minutes_before: number;
}

export interface CalendarMeeting {
  uid: string;
  title: string;
  start_ms: number;
  end_ms: number;
  calendar_name: string;
  attendees: CalendarAttendee[];
  notes_preview?: string | null;
  location?: string | null;
  is_all_day: boolean;
  brief_markdown?: string | null;
}

export interface MeetingBriefResponse {
  brief_markdown: string;
  related_ids: string[];
}

export type DictationPhase = "idle" | "recording" | "transcribing" | "done" | "error";

export interface DictationStatusView {
  phase: DictationPhase;
  elapsed_ms: number;
  level?: number;
  text?: string | null;
  pasted: boolean;
  error?: string | null;
}

export interface DictationHistoryItem {
  id: string;
  text: string;
  created_at_ms: number;
  pasted: boolean;
}

export type WebhookTrigger = "transcription" | "analysis" | "both";

export interface WebhookConfig {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  trigger: WebhookTrigger;
  project_filter?: string | null;
  auth_header?: string | null;
}

export type DiarizationProvider =
  | "builtin"
  | "sherpa_onnx"
  | "local_http"
  | "cloud";

export type DiarizationScope = "other_only" | "all_tracks";

export type DiarizationModelKind = "segmentation" | "embedding";

export type DictationHudPosition = "bottom" | "top";

export interface DiarizationModelInfo {
  id: string;
  kind: DiarizationModelKind;
  name: string;
  sizeMb: number;
  summaryRu: string;
  summaryEn: string;
  recommended?: boolean;
}

export interface DiarizationSettings {
  enabled: boolean;
  provider: DiarizationProvider;
  scope: DiarizationScope;
  min_speakers: number;
  max_speakers: number;
  threshold_percent: number;
  min_segment_ms: number;
  segmentation_model_id: string;
  embedding_model_id: string;
  custom_dir: string | null;
  custom_segmentation_path: string | null;
  custom_embedding_path: string | null;
  endpoint_url: string | null;
  api_key: string | null;
  use_calendar_names: boolean;
}

export interface DiarizationEndpointTestResult {
  ok: boolean;
  message: string;
}

export interface WebhookTestResult {
  ok: boolean;
  status?: number | null;
  message: string;
}

export interface ModelInfo {
  id: ModelId;
  engine: AsrEngine;
  name: string;
  sizeMb: number;
  summary: string;
  badge?: string;
  supportsRu?: boolean;
  langGroup?: "ru" | "multi" | "en";
  recommended?: boolean;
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
  universal_found?: boolean;
  apple_intelligence_available?: boolean;
  whisper_found: boolean;
  whisper_path: string | null;
  sherpa_found: boolean;
  sherpa_path: string | null;
  can_auto_download_sherpa: boolean;
  sherpa_diarizer_found?: boolean;
  installed_diarization_models?: string[];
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
  custom_gguf_model_path?: string | null;
  model_unload_timeout_secs?: number;
  remove_filler_words?: boolean;
  preferred_microphone?: string | null;
  clamshell_microphone?: string | null;
  ui_language: string;
  global_shortcut_enabled?: boolean;
  shortcuts?: ShortcutsSettings;
  autostart_enabled?: boolean;
  start_hidden?: boolean;
  audio_feedback_enabled?: boolean;
  retention_days?: number | null;
  show_whats_new_on_update?: boolean;
  last_seen_version?: string | null;
  post_transcription_hook_enabled?: boolean;
  post_transcription_hook_path?: string | null;
  auto_check_updates?: boolean;
  auto_install_updates?: boolean;
  deduplicate_echo?: boolean;
  echo_cancellation_dsp?: boolean;
  call_detection_enabled?: boolean;
  call_detection_auto_start?: boolean;
  call_detection_ignored_apps?: string[];
  silence_auto_stop_minutes?: number;
  tray_memory_saver?: boolean;
  dictation_enabled?: boolean;
  dictation_ai_polish?: boolean;
  dictation_auto_paste?: boolean;
  dictation_hud_position?: DictationHudPosition;
  diarize_other_track?: boolean;
  diarization_max_speakers?: number;
  custom_diarization_dir?: string | null;
  diarization?: DiarizationSettings;
  calendar?: CalendarSettings;
  webhooks?: WebhookConfig[];
  engine_models?: Partial<Record<AsrEngine, ModelId>>;
  ai: AiSettings;
  screen_capture?: ScreenCaptureSettings;
}

export interface LiveBookmarkResult {
  timestamp_ms: number;
  memo: string;
}

export interface CallDetectedPayload {
  app_name: string;
  session_key: string;
  auto_start_secs?: number | null;
}

export interface RecordingStatusView {
  conversation_id: string;
  elapsed_ms: number;
  microphone_active: boolean;
  system_active: boolean;
  microphone_level: number;
  system_level: number;
  live_turns: TranscriptTurn[];
  live_memo?: string;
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
  project_id?: string | null;
  has_user_notes?: boolean;
  error_message: string | null;
}

export interface SearchRecordingHit {
  conversation_id: string;
  snippet: string;
  source: "transcript" | "summary" | "screen" | "notes" | "title" | string;
  timestamp_ms: number | null;
  rank: number;
}

export interface AudioTracksAvailability {
  microphone: boolean;
  system: boolean;
}

export type SidebarView = "library" | "ask";

export interface AskHistoryTurn {
  role: "user" | "assistant";
  content: string;
}

export interface AskScope {
  mode: "all" | "current" | "project" | "selected";
  conversation_id?: string | null;
  conversation_ids?: string[];
  project?: string | null;
  date_from_ms?: number | null;
  date_to_ms?: number | null;
}

export interface AskCitation {
  conversation_id: string;
  title: string;
  date?: string;
  timestamp_ms: number;
  quote: string;
  source?: "transcript" | "screen" | "notes" | string;
}

export interface AskAnswer {
  answer: string;
  citations: AskCitation[];
  model: string;
  session_id?: string | null;
}

export interface AskChunkPayload {
  request_id: string;
  delta: string;
  done: boolean;
}

export interface AskSessionSummary {
  id: string;
  title: string;
  scope: AskScope;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface AskMessageRecord {
  id: string;
  role: "user" | "assistant" | string;
  content: string;
  citations: AskCitation[];
  model?: string | null;
  created_at_ms: number;
}

export interface AskSessionDetail {
  session: AskSessionSummary;
  messages: AskMessageRecord[];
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
  notes?: AnalysisNoteV1[];
  user_notes?: string;
  project_id?: string | null;
  attendees?: CalendarAttendee[];
  screenshots?: ScreenshotEntry[];
  audio_base_url: string | null;
  audio_tracks: AudioTracksAvailability;
  analyzing_conversation_id: string | null;
  analysis_stage?: string | null;
  batch_progress?: BatchProgressView | null;
  llama?: LlamaStatusView;
  error_message: string | null;
}

