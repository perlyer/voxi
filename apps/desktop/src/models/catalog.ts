import defaultAiTemplatesData from "./defaultAiTemplates.json";
import type {
  AiProjectRule,
  AiSettings,
  AiTemplate,
  AsrEngine,
  DiarizationModelInfo,
  DiarizationSettings,
  ModelId,
  ModelInfo,
  ScreenCaptureSettings,
  ShortcutsSettings,
  TranscriptTurn,
} from "./types";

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

const DEFAULT_AI_TEMPLATES_EN: readonly AiTemplate[] =
  defaultAiTemplatesData.en;
const DEFAULT_AI_TEMPLATES: readonly AiTemplate[] = defaultAiTemplatesData.ru;

export function defaultAiTemplatesForLang(lang?: string): AiTemplate[] {
  const source = lang?.toLowerCase().startsWith("en")
    ? DEFAULT_AI_TEMPLATES_EN
    : DEFAULT_AI_TEMPLATES;
  return source.map((t) => ({ ...t }));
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

export const DEFAULT_SHORTCUTS_SETTINGS: ShortcutsSettings = {
  toggle_recording: "CmdOrCtrl+Shift+0",
  quick_screenshot: "CmdOrCtrl+Shift+9",
  quick_annotate: "CmdOrCtrl+Shift+8",
  toggle_screen_pause: "CmdOrCtrl+Shift+7",
  toggle_dictation: "CmdOrCtrl+Shift+6",
};

export const ASR_MODELS: readonly ModelInfo[] = [
  // Built-in Universal GGUF catalog (transcribe-cpp — zero external binaries)
  {
    id: "parakeet_tdt_v3",
    engine: "universal",
    name: "Parakeet TDT 0.6B v3",
    sizeMb: 705,
    badge: "TOP",
    supportsRu: true,
    langGroup: "multi",
    recommended: true,
  },
  {
    id: "giga_am_v4_rnnt_gguf",
    engine: "universal",
    name: "GigaAM v4 RNN-T (GGUF)",
    sizeMb: 243,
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
    badge: "30L",
    supportsRu: true,
    langGroup: "multi",
    recommended: true,
  },
  {
    id: "whisper_large_v3_turbo_gguf",
    engine: "universal",
    name: "Whisper Large v3 Turbo (GGUF)",
    sizeMb: 845,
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
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "giga_am_v3_rnnt_gguf",
    engine: "universal",
    name: "GigaAM v3 RNN-T (GGUF)",
    sizeMb: 261,
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "giga_am_v3_ctc_gguf",
    engine: "universal",
    name: "GigaAM v3 CTC (GGUF)",
    sizeMb: 260,
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "qwen3_asr_1_7b",
    engine: "universal",
    name: "Qwen3-ASR 1.7B",
    sizeMb: 2084,
    badge: "PRO",
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "canary_1b_v2",
    engine: "universal",
    name: "Canary 1B v2",
    sizeMb: 1091,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "whisper_small_gguf",
    engine: "universal",
    name: "Whisper Small (GGUF)",
    sizeMb: 257,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "whisper_medium_gguf",
    engine: "universal",
    name: "Whisper Medium (GGUF)",
    sizeMb: 793,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "cohere_transcribe_2_nano",
    engine: "universal",
    name: "Cohere Transcribe 2 Nano",
    sizeMb: 503,
    langGroup: "en",
  },
  {
    id: "cohere_transcribe_2",
    engine: "universal",
    name: "Cohere Transcribe 2",
    sizeMb: 2243,
    langGroup: "en",
  },
  {
    id: "sense_voice_small",
    engine: "universal",
    name: "SenseVoice Small",
    sizeMb: 241,
    langGroup: "en",
  },
  {
    id: "moonshine_base",
    engine: "universal",
    name: "Moonshine Base",
    sizeMb: 74,
    badge: "EN",
    langGroup: "en",
  },
  // Legacy whisper.cpp external server models
  {
    id: "base",
    engine: "whisper",
    name: "Base",
    sizeMb: 148,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "small",
    engine: "whisper",
    name: "Small",
    sizeMb: 488,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "large_v3_turbo",
    engine: "whisper",
    name: "Large v3 Turbo",
    sizeMb: 574,
    supportsRu: true,
    langGroup: "multi",
  },
  {
    id: "podlodka_turbo_ru",
    engine: "whisper",
    name: "Podlodka Turbo RU",
    sizeMb: 834,
    badge: "RU",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "large_v3",
    engine: "whisper",
    name: "Large v3",
    sizeMb: 1031,
    supportsRu: true,
    langGroup: "multi",
  },
  // Legacy sherpa-onnx GigaAM models
  {
    id: "giga_am_v3_e2e_rnnt",
    engine: "giga_am",
    name: "GigaAM v3 RNN-T",
    sizeMb: 222,
    badge: "TOP",
    supportsRu: true,
    langGroup: "ru",
  },
  {
    id: "giga_am_v3_e2e_ctc",
    engine: "giga_am",
    name: "GigaAM v3 CTC",
    sizeMb: 215,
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

export const DEFAULT_DIARIZATION_SETTINGS: DiarizationSettings = {
  enabled: false,
  provider: "builtin",
  scope: "other_only",
  min_speakers: 0,
  max_speakers: 4,
  threshold_percent: 50,
  min_segment_ms: 600,
  segmentation_model_id: "pyannote_seg_3_0_int8",
  embedding_model_id: "3dspeaker_eres2net",
  custom_dir: null,
  custom_segmentation_path: null,
  custom_embedding_path: null,
  endpoint_url: null,
  api_key: null,
  use_calendar_names: true,
};

export const DIARIZATION_MODELS: readonly DiarizationModelInfo[] = [
  {
    id: "pyannote_seg_3_0_int8",
    kind: "segmentation",
    name: "Pyannote Segmentation 3.0 (INT8)",
    sizeMb: 2,
    recommended: true,
  },
  {
    id: "pyannote_seg_3_0",
    kind: "segmentation",
    name: "Pyannote Segmentation 3.0 (FP32)",
    sizeMb: 6,
  },
  {
    id: "reverb_diarization_v1",
    kind: "segmentation",
    name: "Rev AI Reverb Diarization v1",
    sizeMb: 10,
  },
  {
    id: "3dspeaker_eres2net",
    kind: "embedding",
    name: "3D-Speaker ERes2Net Base",
    sizeMb: 39,
    recommended: true,
  },
  {
    id: "nemo_titanet_small",
    kind: "embedding",
    name: "NVIDIA NeMo TitaNet Small",
    sizeMb: 40,
  },
  {
    id: "wespeaker_resnet34",
    kind: "embedding",
    name: "WeSpeaker VoxCeleb ResNet34",
    sizeMb: 26,
  },
];

