declare const __APP_VERSION__: string | undefined;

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
  max_dimension: 2560,
  excluded_apps: [...DEFAULT_EXCLUDED_APPS],
  disk_budget_mb: 500,
  filmstrip_retention_days: 14,
  ocr_enabled: false,
  auto_link_ai: true,
};

export function defaultScreenCaptureSettings(
  platform?: string,
): ScreenCaptureSettings {
  return {
    ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
    excluded_apps: [...DEFAULT_EXCLUDED_APPS],
    ocr_enabled: platform === "macos",
  };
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

export const DEFAULT_AI_TEMPLATES_EN: readonly AiTemplate[] = [
  {
    id: "summary",
    name: "Meeting Summary",
    filename: "summary.md",
    prompt:
      "Write a structured Markdown meeting summary in the language of the conversation:\n" +
      "## Overview\n2–4 sentences covering the core topic and outcome.\n\n" +
      "## Key Decisions\n- Concise bullets with concrete agreements and [MM:SS] timestamps.\n\n" +
      "## Important Details\n- Main topics, arguments, and constraints with [MM:SS] timestamps.\n\n" +
      "## Open Questions\n- What remains unresolved or needs follow-up.\n\n" +
      "Be concise and never invent facts absent from the transcript.",
    run_by_default: true,
  },
  {
    id: "tasks",
    name: "Task List",
    filename: "tasks.md",
    prompt:
      "Extract all concrete tasks, edits, and action items from the conversation as a Markdown checklist in the language of the conversation.\n" +
      "Group by sections:\n## Next Actions\n- [ ] **[Owner, if mentioned]** Concrete task — brief context [MM:SS]\n\n" +
      "## Backlog / Later\n- [ ] ...\n\n" +
      "## Waiting On / Dependencies\n- Who or what is blocking progress.\n\n" +
      "Include only tasks actually discussed, with zero fluff.",
    run_by_default: true,
  },
  {
    id: "roadmap",
    name: "Roadmap / Plan",
    filename: "roadmap.md",
    prompt:
      "Compile a product roadmap and execution plan from this meeting in Markdown in the language of the conversation:\n" +
      "## Features & Improvements\n- Planned product or UI changes with [MM:SS] timestamps.\n\n" +
      "## Bugs & Tech Debt\n- Broken areas or refactoring items mentioned.\n\n" +
      "## Ideas & Hypotheses\n- Future explorations or experiments to validate.\n\n" +
      "## Next Milestone\n- What we are aiming to reach by the next sync.",
    run_by_default: false,
  },
];

export function defaultAiTemplatesForLang(lang?: string): AiTemplate[] {
  const source = lang?.toLowerCase().startsWith("en")
    ? DEFAULT_AI_TEMPLATES_EN
    : DEFAULT_AI_TEMPLATES;
  return source.map((t) => ({ ...t }));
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

export function matchProjectRule(
  rules: readonly AiProjectRule[] | undefined,
  title: string | null | undefined,
  turns: readonly TranscriptTurn[],
): AiProjectRule | null {
  if (!rules || rules.length === 0) return null;
  const titleLower = (title ?? "").toLowerCase();
  const transcriptLower = turns
    .map((t) => t.text)
    .join(" ")
    .toLowerCase();

  let best: { score: number; rule: AiProjectRule } | null = null;
  for (const rule of rules) {
    if (!rule.enabled) continue;
    const keywords = rule.match_keywords
      .map((rawKw) => rawKw.trim().toLowerCase())
      .filter((kw) => kw.length > 0);
    if (keywords.length === 0) continue;
    let score = 0;
    for (const kw of keywords) {
      if (titleLower.includes(kw)) score += 3;
      if (transcriptLower.includes(kw)) score += 1;
    }
    if (score > 0 && (!best || score > best.score)) {
      best = { score, rule };
    }
  }
  return best?.rule ?? null;
}

export const DEFAULT_AI_TEMPLATES: readonly AiTemplate[] = [
  {
    id: "summary",
    name: "Саммари встречи",
    filename: "summary.md",
    prompt:
      "Сделай структурированное саммари созвона в Markdown на языке разговора:\n" +
      "## Суть встречи\n2–4 предложения о главном.\n\n" +
      "## Ключевые решения\n- Короткие пункты с конкретными договорённостями и таймкодами [MM:SS].\n\n" +
      "## Важные темы и детали\n- Основные обсуждённые вопросы, аргументы и ограничения с таймкодами [MM:SS].\n\n" +
      "## Открытые вопросы\n- Что осталось решить или уточнить на следующей встрече.\n\n" +
      "Пиши без воды и не выдумывай факты, которых не было в транскрипте.",
    run_by_default: true,
  },
  {
    id: "tasks",
    name: "Таск-лист",
    filename: "tasks.md",
    prompt:
      "Извлеки все конкретные задачи, правки и action items из разговора в формате Markdown чек-листа на языке разговора.\n" +
      "Сгруппируй по блокам:\n## Ближайшие задачи\n- [ ] **[Ответственный, если назван]** Конкретная задача — краткий контекст [MM:SS]\n\n" +
      "## В бэклог / Позже\n- [ ] ...\n\n" +
      "## Ожидания / Зависимости\n- Кого или чего ждём.\n\n" +
      "Добавляй только реально прозвучавшие задачи, без общих фраз.",
    run_by_default: true,
  },
  {
    id: "roadmap",
    name: "Roadmap / План",
    filename: "roadmap.md",
    prompt:
      "Собери продуктовый roadmap и план доработок по итогам встречи в Markdown на языке разговора:\n" +
      "## Фичи и улучшения\n- Что решили добавить или изменить в продукте/интерфейсе с таймкодами [MM:SS].\n\n" +
      "## Баги и техдолг\n- Что сломано или требует рефакторинга.\n\n" +
      "## Идеи и гипотезы\n- Что обсудили на будущее / требует проверки.\n\n" +
      "## Следующий шаг / Веха\n- К чему идём к следующему созвону.",
    run_by_default: false,
  },
];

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
  templates: DEFAULT_AI_TEMPLATES.map((t) => ({ ...t })),
  project_rules: [],
  export_folder: null,
  auto_export_notes: false,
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
}

export const DEFAULT_SHORTCUTS_SETTINGS: ShortcutsSettings = {
  toggle_recording: "CmdOrCtrl+Shift+0",
  quick_screenshot: "CmdOrCtrl+Shift+9",
  quick_annotate: "CmdOrCtrl+Shift+8",
  toggle_screen_pause: "CmdOrCtrl+Shift+7",
};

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

export const ASR_MODELS: readonly ModelInfo[] = [
  // Built-in Universal GGUF catalog (transcribe-cpp — zero external binaries)
  {
    id: "parakeet_tdt_v3",
    engine: "universal",
    name: "Parakeet TDT 0.6B v3",
    sizeMb: 705,
    summary: "Сверхбыстрая мультиязычная (25 языков, RU + EN)",
    badge: "TOP",
    supportsRu: true,
    langGroup: "multi",
    recommended: true,
  },
  {
    id: "giga_am_v4_rnnt_gguf",
    engine: "universal",
    name: "GigaAM v4 RNN-T",
    sizeMb: 243,
    summary: "Новый Сбер GigaAM v4 для русского и английского",
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
    recommended: true,
  },
  {
    id: "qwen3_asr_0_6b",
    engine: "universal",
    name: "Qwen3-ASR 0.6B",
    sizeMb: 811,
    summary: "Точная мультиязычная модель (30 языков, RU + EN)",
    badge: "30L",
    supportsRu: true,
    langGroup: "multi",
    recommended: true,
  },
  {
    id: "whisper_large_v3_turbo_gguf",
    engine: "universal",
    name: "Whisper Large v3 Turbo",
    sizeMb: 845,
    summary: "100 языков, встроенный GGUF без внешнего сервера",
    badge: "100L",
    supportsRu: true,
    langGroup: "multi",
    recommended: true,
  },
  {
    id: "parakeet_ultra",
    engine: "universal",
    name: "Parakeet Ultra",
    sizeMb: 706,
    summary: "Улучшенная точность Parakeet 0.6B (25 языков)",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "giga_am_v3_rnnt_gguf",
    engine: "universal",
    name: "GigaAM v3 RNN-T (GGUF)",
    sizeMb: 261,
    summary: "Сбер GigaAM v3 с пунктуацией, встроенный GGUF",
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "giga_am_v3_ctc_gguf",
    engine: "universal",
    name: "GigaAM v3 CTC (GGUF)",
    sizeMb: 260,
    summary: "Максимально быстрый русский CTC на CPU",
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "qwen3_asr_1_7b",
    engine: "universal",
    name: "Qwen3-ASR 1.7B",
    sizeMb: 2084,
    summary: "Максимальная точность в 30 языках (лучше с GPU)",
    badge: "PRO",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "canary_1b_v2",
    engine: "universal",
    name: "Canary 1B v2",
    sizeMb: 1091,
    summary: "NVIDIA Canary: 25 европейских языков + русский",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "whisper_small_gguf",
    engine: "universal",
    name: "Whisper Small (GGUF)",
    sizeMb: 257,
    summary: "Компактный Whisper для 99 языков на любом CPU",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "whisper_medium_gguf",
    engine: "universal",
    name: "Whisper Medium (GGUF)",
    sizeMb: 793,
    summary: "Сбалансированный Whisper на 99 языков",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "cohere_transcribe_2_nano",
    engine: "universal",
    name: "Cohere Transcribe 2 Nano",
    sizeMb: 503,
    summary: "Быстрая точность для EN и 13 европейских/азиатских языков",
    langGroup: "en",
  },
  {
    id: "cohere_transcribe_2",
    engine: "universal",
    name: "Cohere Transcribe 2",
    sizeMb: 2243,
    summary: "Флагманская точность для EN/EU/CJK (14 языков)",
    langGroup: "en",
  },
  {
    id: "sense_voice_small",
    engine: "universal",
    name: "SenseVoice Small",
    sizeMb: 241,
    summary: "Молниеносная модель для EN / ZH / JA / KO",
    langGroup: "en",
  },
  {
    id: "moonshine_base",
    engine: "universal",
    name: "Moonshine Base",
    sizeMb: 74,
    summary: "Сверхлёгкая английская модель (~74 МБ)",
    badge: "EN",
    langGroup: "en",
  },
  // Legacy whisper.cpp external server models
  {
    id: "base",
    engine: "whisper",
    name: "Base",
    sizeMb: 148,
    summary: "Быстрая, работает на любом CPU",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "small",
    engine: "whisper",
    name: "Small",
    sizeMb: 488,
    summary: "Баланс скорости и точности",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "large_v3_turbo",
    engine: "whisper",
    name: "Large v3 Turbo",
    sizeMb: 574,
    summary: "Быстрая мультиязычная (Metal / CUDA)",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "podlodka_turbo_ru",
    engine: "whisper",
    name: "Podlodka Turbo RU",
    sizeMb: 834,
    summary: "Русский файн-тюн Large v3 Turbo",
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "large_v3",
    engine: "whisper",
    name: "Large v3",
    sizeMb: 1031,
    summary: "Полная Whisper Large v3",
    supportsRu: true,
    langGroup: "multi",
  },
  // Legacy sherpa-onnx GigaAM models
  {
    id: "giga_am_v3_e2e_rnnt",
    engine: "giga_am",
    name: "GigaAM v3 RNN-T",
    sizeMb: 222,
    summary: "Сбер E2E RNN-T с пунктуацией (лучшая точность RU)",
    badge: "TOP",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "giga_am_v3_e2e_ctc",
    engine: "giga_am",
    name: "GigaAM v3 CTC",
    sizeMb: 215,
    summary: "Сбер E2E CTC с пунктуацией (быстрая)",
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
];

export function modelsForEngine(engine: AsrEngine): ModelInfo[] {
  return ASR_MODELS.filter((m) => m.engine === engine);
}

export function defaultModelForEngine(engine: AsrEngine): ModelId {
  if (engine === "universal") return "parakeet_tdt_v3";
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
  universal_found?: boolean;
  apple_intelligence_available?: boolean;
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
  show_graph?: boolean;
  show_whats_new_on_update?: boolean;
  last_seen_version?: string | null;
  post_transcription_hook_enabled?: boolean;
  post_transcription_hook_path?: string | null;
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
  notes?: AnalysisNoteV1[];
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
      show_graph: candidate.settings.show_graph ?? true,
      show_whats_new_on_update: candidate.settings.show_whats_new_on_update ?? true,
      last_seen_version: candidate.settings.last_seen_version ?? null,
      post_transcription_hook_enabled: candidate.settings.post_transcription_hook_enabled ?? false,
      post_transcription_hook_path: candidate.settings.post_transcription_hook_path ?? null,
      auto_check_updates: candidate.settings.auto_check_updates ?? true,
      auto_install_updates: candidate.settings.auto_install_updates ?? false,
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
          screen_capture: candidate.recording.screen_capture ?? null,
        }
      : null,
    analysis: candidate.analysis ?? null,
    notes: Array.isArray(candidate.notes) ? candidate.notes : [],
    screenshots: Array.isArray(candidate.screenshots) ? candidate.screenshots : [],
    audio_base_url: candidate.audio_base_url ?? null,
    audio_tracks: candidate.audio_tracks ?? { microphone: false, system: false },
    related_recordings: candidate.related_recordings ?? [],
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
