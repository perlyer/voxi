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
    summaryRu: "Сверхбыстрая квантизированная сегментация спикеров (~2 МБ)",
    summaryEn: "Ultra-fast quantized speaker segmentation (~2 MB)",
    recommended: true,
  },
  {
    id: "pyannote_seg_3_0",
    kind: "segmentation",
    name: "Pyannote Segmentation 3.0 (FP32)",
    sizeMb: 6,
    summaryRu: "Полная точность Pyannote 3.0 сегментации (~6 МБ)",
    summaryEn: "Full-precision Pyannote 3.0 segmentation (~6 MB)",
  },
  {
    id: "reverb_diarization_v1",
    kind: "segmentation",
    name: "Rev AI Reverb Diarization v1",
    sizeMb: 10,
    summaryRu: "Модель сегментации Rev AI Reverb (~10 МБ)",
    summaryEn: "Rev AI speaker segmentation model (~10 MB)",
  },
  {
    id: "3dspeaker_eres2net",
    kind: "embedding",
    name: "3D-Speaker ERes2Net Base",
    sizeMb: 39,
    summaryRu: "Сбалансированный мультиязычный экстрактор голоса (~39 МБ)",
    summaryEn: "Balanced multilingual voice embedding extractor (~39 MB)",
    recommended: true,
  },
  {
    id: "nemo_titanet_small",
    kind: "embedding",
    name: "NVIDIA NeMo TitaNet Small",
    sizeMb: 40,
    summaryRu: "Быстрая и точная верификация голосов (~40 МБ)",
    summaryEn: "Fast accurate speaker verification embeddings (~40 MB)",
  },
  {
    id: "wespeaker_resnet34",
    kind: "embedding",
    name: "WeSpeaker VoxCeleb ResNet34",
    sizeMb: 26,
    summaryRu: "Компактная embedding-модель ResNet34 (~26 МБ)",
    summaryEn: "Lightweight ResNet34 embedding model (~26 MB)",
  },
];

