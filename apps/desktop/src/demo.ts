/// <reference types="vite/client" />

import {
  APP_VERSION,
  DEFAULT_SCREEN_CAPTURE_SETTINGS,
  type AskAnswer,
  type DesktopViewState,
  type EntityKind,
  type KnowledgeGraphView,
  type RecordingSummary,
  type ScreenshotEntry,
} from "./model";

export type DemoPreset =
  | "hero"
  | "visuals"
  | "recording"
  | "settings"
  | "settings-screen"
  | "settings-shortcuts"
  | "onboarding"
  | "graph"
  | "ask";

export function getDemoPreset(): DemoPreset | null {
  if (!import.meta.env.DEV || typeof window === "undefined") {
    return null;
  }
  const param = new URLSearchParams(window.location.search).get("demo");
  if (
    param === "hero" ||
    param === "visuals" ||
    param === "recording" ||
    param === "settings" ||
    param === "settings-screen" ||
    param === "settings-shortcuts" ||
    param === "onboarding" ||
    param === "graph" ||
    param === "ask"
  ) {
    return param;
  }
  return null;
}

function demoSlideDataUrl(svgBody: string): string {
  const fullSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 960 540" width="960" height="540">${svgBody}</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(fullSvg)}`;
}

const DEMO_SCREENSHOTS: ScreenshotEntry[] = [
  {
    id: "s_004000",
    timestamp_ms: 4_000,
    end_timestamp_ms: 14_000,
    intervals: [{ start_ms: 4_000, end_ms: 14_000 }],
    relative_path: demoSlideDataUrl(`
      <rect width="960" height="540" fill="#08080b"/>
      <rect x="28" y="28" width="904" height="484" rx="14" fill="#0f0f14" stroke="#262632" stroke-width="2"/>
      <text x="56" y="76" fill="#ff6b00" font-family="monospace" font-size="16" font-weight="bold">APPLE METAL ASR LATENCY · WHISPER.CPP</text>
      <line x1="56" y1="96" x2="904" y2="96" stroke="#1e1e28"/>
      <g font-family="monospace" font-size="14" fill="#94a3b8">
        <text x="72" y="160">CPU Fallback</text>
        <rect x="250" y="140" width="540" height="28" rx="6" fill="#1e293b"/>
        <text x="804" y="160" fill="#e2e8f0">1.84s</text>
        <text x="72" y="220">Metal Q5_0</text>
        <rect x="250" y="200" width="235" height="28" rx="6" fill="#ff6b00"/>
        <text x="500" y="220" fill="#ff6b00" font-weight="bold">0.72s</text>
        <text x="72" y="280">GigaAM v3 RNN-T</text>
        <rect x="250" y="260" width="190" height="28" rx="6" fill="#3ecf8e"/>
        <text x="454" y="280" fill="#3ecf8e" font-weight="bold">0.58s</text>
      </g>
      <rect x="56" y="334" width="848" height="142" rx="10" fill="#0a0a0e" stroke="#22222c"/>
      <text x="76" y="370" fill="#e2e8f0" font-family="monospace" font-size="15">Tile-MAD Visual Diff: 57.6 KB/frame · Auto-align post-call</text>
      <text x="76" y="404" fill="#94a3b8" font-family="monospace" font-size="14">ScreenCaptureKit → FLAC Spool + Visual Keyframes → Obsidian</text>
      <rect x="708" y="352" width="172" height="92" rx="8" fill="none" stroke="#ff6b00" stroke-width="3"/>
      <line x1="650" y1="398" x2="700" y2="398" stroke="#ff6b00" stroke-width="3"/>
    `),
    width: 960,
    height: 540,
    app_name: "Figma",
    window_title: "Architecture — Metal ASR & Visual Memory",
    trigger: "manual",
    status: "promoted",
    score_bps: 9200,
    pinned: true,
    caption: "Metal + GigaAM latency comparison (< 800 ms)",
    ocr_text: "Apple Metal ASR Latency whisper.cpp Tile-MAD Visual Diff",
    linked_turn_index: 0,
    annotations: {
      schema_version: 1,
      items: [
        {
          kind: "rect",
          id: "a1",
          x: 0.72,
          y: 0.64,
          w: 0.2,
          h: 0.18,
          color: "#ff6b00",
          stroke_width: 0.004,
        },
      ],
    },
  },
  {
    id: "s_022000",
    timestamp_ms: 22_000,
    end_timestamp_ms: 34_000,
    intervals: [{ start_ms: 22_000, end_ms: 34_000 }],
    relative_path: demoSlideDataUrl(`
      <rect width="960" height="540" fill="#08080b"/>
      <rect x="28" y="28" width="904" height="484" rx="14" fill="#0f0f14" stroke="#262632" stroke-width="2"/>
      <text x="56" y="76" fill="#3ecf8e" font-family="monospace" font-size="16" font-weight="bold">CROSS-PLATFORM AUDIO &amp; SCREEN PIPELINE</text>
      <line x1="56" y1="96" x2="904" y2="96" stroke="#1e1e28"/>
      <rect x="64" y="140" width="240" height="110" rx="10" fill="#13131b" stroke="#3ecf8e" stroke-width="2"/>
      <text x="86" y="182" fill="#e2e8f0" font-family="monospace" font-size="16">ScreenCaptureKit</text>
      <text x="86" y="210" fill="#94a3b8" font-family="monospace" font-size="13">macOS Audio + Screen</text>
      <rect x="360" y="140" width="240" height="110" rx="10" fill="#13131b" stroke="#ff6b00" stroke-width="2"/>
      <text x="382" y="182" fill="#e2e8f0" font-family="monospace" font-size="16">WASAPI Loopback</text>
      <text x="382" y="210" fill="#94a3b8" font-family="monospace" font-size="13">Windows GDI + FLAC</text>
      <rect x="656" y="140" width="240" height="110" rx="10" fill="#13131b" stroke="#38bdf8" stroke-width="2"/>
      <text x="678" y="182" fill="#e2e8f0" font-family="monospace" font-size="16">PipeWire / Pulse</text>
      <text x="678" y="210" fill="#94a3b8" font-family="monospace" font-size="13">Linux Dual-Track</text>
      <rect x="64" y="304" width="832" height="156" rx="10" fill="#0a0a0e" stroke="#22222c"/>
      <text x="86" y="346" fill="#e2e8f0" font-family="monospace" font-size="15">Post-Call Screen Alignment</text>
      <text x="86" y="382" fill="#94a3b8" font-family="monospace" font-size="14">Deictic Cues + VAD Markers + On-Device OCR + 12s NMS</text>
      <text x="86" y="418" fill="#ff6b00" font-family="monospace" font-size="14">Zero bot joins · Zero cloud telemetry · Local SQLite FTS5</text>
    `),
    width: 960,
    height: 540,
    app_name: "Excalidraw",
    window_title: "Dual-Track Audio + Screen Topology",
    trigger: "auto",
    status: "promoted",
    score_bps: 8700,
    pinned: false,
    caption: "Cross-platform capture architecture",
    ocr_text: "ScreenCaptureKit WASAPI Loopback PipeWire Post-Call Alignment",
    linked_turn_index: 2,
    annotations: { schema_version: 1, items: [] },
  },
  {
    id: "s_046000",
    timestamp_ms: 46_000,
    end_timestamp_ms: 56_000,
    intervals: [{ start_ms: 46_000, end_ms: 56_000 }],
    relative_path: demoSlideDataUrl(`
      <rect width="960" height="540" fill="#09090d"/>
      <rect x="44" y="44" width="872" height="452" rx="12" fill="#101016" stroke="#262632"/>
      <text x="72" y="102" fill="#94a3b8" font-family="monospace" font-size="18">TERMINAL · CARGO TEST --WORKSPACE</text>
      <text x="72" y="156" fill="#3ecf8e" font-family="monospace" font-size="16">test result: ok. 112 passed; 0 failed</text>
      <text x="72" y="198" fill="#e2e8f0" font-family="monospace" font-size="15">voxi-screen-capture · 15 passed</text>
    `),
    width: 960,
    height: 540,
    app_name: "Terminal",
    window_title: "cargo test --workspace",
    trigger: "auto",
    status: "filmstrip",
    score_bps: 3400,
    pinned: false,
    caption: null,
    ocr_text: "cargo test workspace ok passed",
    linked_turn_index: null,
    annotations: { schema_version: 1, items: [] },
  },
];

const DEMO_RECORDINGS: RecordingSummary[] = [
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000001",
    title: "Architecture Sync — Metal ASR",
    created_at_ms: Date.UTC(2026, 11, 3, 14, 20),
    duration_ms: (28 * 60 + 14) * 1000,
    status: "ready",
    storage_bytes: Math.round(18.4 * 1024 * 1024),
    has_transcript: true,
    has_analysis: true,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000002",
    title: "Backend Interview · Rust",
    created_at_ms: Date.UTC(2026, 11, 2, 16, 45),
    duration_ms: (42 * 60 + 5) * 1000,
    status: "ready",
    storage_bytes: Math.round(27.1 * 1024 * 1024),
    has_transcript: true,
    has_analysis: false,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000003",
    title: "Product Standup",
    created_at_ms: Date.UTC(2026, 11, 2, 10, 0),
    duration_ms: (14 * 60 + 32) * 1000,
    status: "ready",
    storage_bytes: Math.round(9.2 * 1024 * 1024),
    has_transcript: true,
    has_analysis: false,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000004",
    title: "Design Review — Q4",
    created_at_ms: Date.UTC(2026, 11, 1, 13, 15),
    duration_ms: (19 * 60 + 47) * 1000,
    status: "ready",
    storage_bytes: Math.round(12.6 * 1024 * 1024),
    has_transcript: true,
    has_analysis: false,
    error_message: null,
  },
];

export function buildDemoState(preset: DemoPreset, tick = 0): DesktopViewState {
  const base: DesktopViewState = {
    revision: 1 + tick,
    stage: "result_ready",
    engine: {
      platform: "macos",
      server_found: true,
      server_path: "/opt/homebrew/bin/whisper-server",
      can_auto_download_engine: false,
      whisper_found: true,
      whisper_path: "/opt/homebrew/bin/whisper-server",
      sherpa_found: true,
      sherpa_path: "/Users/demo/Library/Application Support/io.github.perlyer.voxi/whisper/sherpa/bin/sherpa-onnx-offline",
      can_auto_download_sherpa: true,
      universal_found: true,
      apple_intelligence_available: true,
      installed_models: [
        "parakeet_tdt_v3",
        "giga_am_v4_rnnt_gguf",
        "qwen3_asr_0_6b",
        "large_v3_turbo",
        "giga_am_v3_e2e_rnnt",
      ],
      active_model_installed: true,
      download_progress: null,
      preflight_issues: [],
    },
    settings: {
      asr_engine: "universal",
      model_id: "parakeet_tdt_v3",
      backend: "metal",
      language: "auto",
      transcription_mode: "live",
      custom_vocabulary: ["Kubernetes", "PostgreSQL", "Tauri", "whisper.cpp"],
      custom_binary_path: null,
      custom_sherpa_path: null,
      ui_language: "en",
      global_shortcut_enabled: true,
      show_graph: true,
      show_whats_new_on_update: true,
      last_seen_version: APP_VERSION,
      auto_check_updates: true,
      auto_install_updates: false,
      screen_capture: {
        ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
        mode: "auto",
      },
      ai: {
        provider: "local",
        base_url: "http://127.0.0.1:11434/v1",
        model: "qwen3:8b",
        api_key: "",
        auto_analyze: false,
        analysis_preset: "auto",
        managed_gguf_path: null,
      },
    },
    llama: {
      server_found: true,
      server_path: "/opt/homebrew/bin/llama-server",
      running: false,
      active_model_path: null,
      active_model_name: null,
      base_url: null,
      installed_models: [
        {
          name: "Qwen3-4B-Q4_K_M",
          path: "/Users/demo/Library/Application Support/io.github.perlyer.voxi/llama/models/Qwen3-4B-Q4_K_M.gguf",
          size_bytes: 2_496_790_528,
        },
      ],
      catalog: [
        {
          id: "qwen3_4b",
          name: "Qwen3 4B (Q4_K_M)",
          filename: "Qwen3-4B-Q4_K_M.gguf",
          url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf",
          size_mb: 2381,
          summary: "Fast & accurate RU/EN local LLM",
        },
        {
          id: "qwen3_8b",
          name: "Qwen3 8B (Q4_K_M)",
          filename: "Qwen3-8B-Q4_K_M.gguf",
          url: "https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf",
          size_mb: 4794,
          summary: "Higher depth for long calls",
        },
        {
          id: "gemma3_4b",
          name: "Gemma 3 4B IT (Q4_K_M)",
          filename: "google_gemma-3-4b-it-Q4_K_M.gguf",
          url: "https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF/resolve/main/google_gemma-3-4b-it-Q4_K_M.gguf",
          size_mb: 2374,
          summary: "Compact Google multilingual model",
        },
      ],
      last_error: null,
    },
    batch_progress: null,
    recording: null,
    processing: null,
    recordings: DEMO_RECORDINGS,
    selected_conversation_id: DEMO_RECORDINGS[0].conversation_id,
    recording_title: DEMO_RECORDINGS[0].title,
    screenshots: DEMO_SCREENSHOTS,
    audio_base_url: null,
    audio_tracks: {
      microphone: true,
      system: true,
    },
    related_recordings: [
      {
        conversation_id: DEMO_RECORDINGS[1].conversation_id,
        title: DEMO_RECORDINGS[1].title,
        created_at_ms: DEMO_RECORDINGS[1].created_at_ms,
        duration_ms: DEMO_RECORDINGS[1].duration_ms,
        relation: "ai_related",
        reason: "SQLite FTS5 & memory context design",
      },
      {
        conversation_id: DEMO_RECORDINGS[2].conversation_id,
        title: DEMO_RECORDINGS[2].title,
        created_at_ms: DEMO_RECORDINGS[2].created_at_ms,
        duration_ms: DEMO_RECORDINGS[2].duration_ms,
        relation: "shared_entity",
        reason: "Voxi, Timofei",
      },
    ],
    turns: [
      {
        start_ms: 4_000,
        end_ms: 11_000,
        speaker: "You",
        track: "microphone",
        text: "We moved the entire pipeline onto local whisper.cpp — latency on Apple Metal dropped under a second.",
      },
      {
        start_ms: 12_000,
        end_ms: 21_000,
        speaker: "Other",
        track: "system",
        text: "Nice. How are speakers separated without pyannote? On calls it helps to clearly see who said what.",
      },
      {
        start_ms: 22_000,
        end_ms: 34_000,
        speaker: "You",
        track: "microphone",
        text: "Microphone and system audio are captured into separate FLAC tracks: ScreenCaptureKit on macOS, WASAPI loopback on Windows, and PipeWire on Linux.",
      },
      {
        start_ms: 35_000,
        end_ms: 45_000,
        speaker: "Other",
        track: "system",
        text: "And VAD trims silence before inference, so there are zero hallucinations and minimal CPU load.",
      },
      {
        start_ms: 46_000,
        end_ms: 56_000,
        speaker: "You",
        track: "microphone",
        text: "Right, and in Live mode the full transcript is ready about a second after you hit Stop.",
      },
    ],
    analysis: {
      schema_version: 1,
      conversation_id: DEMO_RECORDINGS[0].conversation_id,
      generated_at_ms: Date.UTC(2026, 11, 3, 14, 49),
      model: "qwen2.5:3b",
      title: "Architecture Sync — Metal ASR",
      summary:
        "The team moved local transcription onto whisper.cpp with Apple Metal acceleration, reducing live latency under a second. Dual-track FLAC capture separates speakers directly from OS audio routing while energy VAD eliminates silence hallucinations.",
      key_points: [
        {
          timestamp_ms: 4_000,
          label: "Local whisper.cpp + Metal",
          detail: "End-to-end live transcription latency dropped below one second.",
        },
        {
          timestamp_ms: 22_000,
          label: "Dual-track audio routing",
          detail: "ScreenCaptureKit, WASAPI loopback, and PipeWire cleanly separate You vs Other.",
        },
        {
          timestamp_ms: 35_000,
          label: "VAD silence trimming",
          detail: "Skips empty segments to keep CPU usage and hallucinations minimal.",
        },
      ],
      action_items: [
        {
          owner: "You",
          task: "Publish benchmark numbers for Base and Large v3 Turbo on M-series Macs",
        },
        {
          owner: "Other",
          task: "Verify Live mode turn merging on 45-minute multi-speaker recordings",
        },
      ],
      entities: [
        { kind: "project", name: "Voxi" },
        { kind: "topic", name: "whisper.cpp" },
        { kind: "topic", name: "Apple Metal" },
        { kind: "topic", name: "ScreenCaptureKit" },
      ],
    },
    analyzing_conversation_id: null,
    error_message: null,
  };

  if (preset === "onboarding") {
    return {
      ...base,
      stage: "ready",
      engine: {
        ...base.engine,
        installed_models: ["base"],
        active_model_installed: false,
        preflight_issues: [],
      },
      settings: {
        ...base.settings,
        ui_language: "ru",
      },
      recordings: [],
      selected_conversation_id: null,
      recording_title: null,
      turns: [],
      analysis: null,
    };
  }

  if (preset === "recording") {
    const micWave = [18, 42, 68, 54, 77, 36, 12, 62, 84, 48, 29, 71];
    const sysWave = [8, 14, 52, 74, 41, 63, 22, 10, 49, 69, 34, 16];
    const micLevel = micWave[tick % micWave.length];
    const sysLevel = sysWave[(tick + 3) % sysWave.length];

    return {
      ...base,
      stage: "recording",
      recording: {
        conversation_id: "0194b1a0-1000-7000-8000-000000000099",
        elapsed_ms: 258_000 + tick * 100,
        microphone_active: micLevel > 20,
        system_active: sysLevel > 20,
        microphone_level: micLevel,
        system_level: sysLevel,
        screen_capture: {
          mode: "auto",
          paused: false,
          captured_count: 6,
          excluded_app_active: false,
          last_capture_ms: 254_000,
          last_error: null,
        },
        live_turns: [
          {
            start_ms: 192_000,
            end_ms: 204_000,
            speaker: "Other",
            track: "system",
            text: "Testing WASAPI loopback on Windows and PipeWire monitor on Ubuntu — both tracks stay in sync.",
          },
          {
            start_ms: 210_000,
            end_ms: 224_000,
            speaker: "You",
            track: "microphone",
            text: "Custom vocabulary automatically normalized Kubernetes, PostgreSQL, and Tauri in the output.",
          },
          {
            start_ms: 230_000,
            end_ms: 248_000,
            speaker: "Other",
            track: "system",
            text: "Everything is green in CI across macOS, Windows, and Linux.",
          },
        ],
      },
    };
  }

  return base;
}

export function buildDemoGraph(
  query?: string,
  entityKind?: EntityKind | null,
): KnowledgeGraphView {
  const entities = [
    { id: 1, kind: "project", name: "Voxi", conversation_count: 3 },
    { id: 2, kind: "topic", name: "whisper.cpp", conversation_count: 2 },
    { id: 3, kind: "topic", name: "Apple Metal", conversation_count: 2 },
    { id: 4, kind: "person", name: "Timofei", conversation_count: 2 },
    { id: 5, kind: "company", name: "Acme Cloud", conversation_count: 1 },
    { id: 6, kind: "project", name: "Knowledge Graph", conversation_count: 2 },
  ];

  const conversations = [
    {
      conversation_id: DEMO_RECORDINGS[0].conversation_id,
      title: DEMO_RECORDINGS[0].title,
      created_at_ms: DEMO_RECORDINGS[0].created_at_ms,
      duration_ms: DEMO_RECORDINGS[0].duration_ms,
      summary:
        "Moved local transcription onto whisper.cpp with Apple Metal acceleration and VAD trimming.",
      has_analysis: true,
      entity_ids: [1, 2, 3, 4],
    },
    {
      conversation_id: DEMO_RECORDINGS[1].conversation_id,
      title: DEMO_RECORDINGS[1].title,
      created_at_ms: DEMO_RECORDINGS[1].created_at_ms,
      duration_ms: DEMO_RECORDINGS[1].duration_ms,
      summary:
        "Deep dive on SQLite FTS5 indexing, Rust async runtimes, and Acme Cloud deployment tradeoffs.",
      has_analysis: true,
      entity_ids: [1, 5, 6],
    },
    {
      conversation_id: DEMO_RECORDINGS[2].conversation_id,
      title: DEMO_RECORDINGS[2].title,
      created_at_ms: DEMO_RECORDINGS[2].created_at_ms,
      duration_ms: DEMO_RECORDINGS[2].duration_ms,
      summary:
        "Synced Stage 2 map-reduce summarization and Stage 3 entity chronicle requirements.",
      has_analysis: true,
      entity_ids: [1, 4, 6],
    },
    {
      conversation_id: DEMO_RECORDINGS[3].conversation_id,
      title: DEMO_RECORDINGS[3].title,
      created_at_ms: DEMO_RECORDINGS[3].created_at_ms,
      duration_ms: DEMO_RECORDINGS[3].duration_ms,
      summary: null,
      has_analysis: false,
      entity_ids: [2, 3],
    },
  ];

  const links = [
    {
      source_id: DEMO_RECORDINGS[0].conversation_id,
      target_id: DEMO_RECORDINGS[1].conversation_id,
      relation: "shared_entity",
      reason: "Voxi",
      weight: 1,
    },
    {
      source_id: DEMO_RECORDINGS[0].conversation_id,
      target_id: DEMO_RECORDINGS[2].conversation_id,
      relation: "shared_entity",
      reason: "Voxi, Timofei",
      weight: 2,
    },
    {
      source_id: DEMO_RECORDINGS[1].conversation_id,
      target_id: DEMO_RECORDINGS[2].conversation_id,
      relation: "ai_related",
      reason: "SQLite FTS5 & memory context design",
      weight: 2,
    },
    {
      source_id: DEMO_RECORDINGS[0].conversation_id,
      target_id: DEMO_RECORDINGS[3].conversation_id,
      relation: "shared_entity",
      reason: "whisper.cpp, Apple Metal",
      weight: 2,
    },
    {
      source_id: DEMO_RECORDINGS[1].conversation_id,
      target_id: DEMO_RECORDINGS[2].conversation_id,
      relation: "shared_entity",
      reason: "Voxi, Knowledge Graph",
      weight: 2,
    },
  ];

  const lowerQ = (query ?? "").trim().toLowerCase();
  const kindEntityIds = new Set(
    entities
      .filter((e) => !entityKind || e.kind === entityKind)
      .map((e) => e.id),
  );
  const entityNameById = new Map(entities.map((e) => [e.id, e.name.toLowerCase()]));

  const filteredConversations = conversations
    .filter((conv) => {
      if (entityKind && !conv.entity_ids.some((id) => kindEntityIds.has(id))) {
        return false;
      }
      if (lowerQ) {
        const hit =
          conv.title.toLowerCase().includes(lowerQ) ||
          (conv.summary ?? "").toLowerCase().includes(lowerQ) ||
          conv.entity_ids.some((id) =>
            (entityNameById.get(id) ?? "").includes(lowerQ),
          );
        if (!hit) return false;
      }
      return true;
    })
    .map((conv) => ({
      ...conv,
      entity_ids: entityKind
        ? conv.entity_ids.filter((id) => kindEntityIds.has(id))
        : conv.entity_ids,
    }));

  const visibleConvIds = new Set(filteredConversations.map((c) => c.conversation_id));
  const counts = new Map<number, number>();
  for (const c of filteredConversations) {
    for (const eid of c.entity_ids) {
      counts.set(eid, (counts.get(eid) ?? 0) + 1);
    }
  }

  return {
    entities: entities
      .filter((e) => counts.has(e.id))
      .map((e) => ({ ...e, conversation_count: counts.get(e.id) ?? 0 })),
    conversations: filteredConversations,
    links: links.filter(
      (l) => visibleConvIds.has(l.source_id) && visibleConvIds.has(l.target_id),
    ),
  };
}

export function buildDemoAskAnswer(question: string): AskAnswer {
  return {
    answer: `Based on your local Voxi recordings regarding "${question}": microphone and system audio are captured into separate FLAC tracks without pyannote, and local whisper.cpp inference on Apple Metal drops latency below a second while VAD trims silence.`,
    citations: [
      {
        conversation_id: DEMO_RECORDINGS[0].conversation_id,
        title: DEMO_RECORDINGS[0].title,
        timestamp_ms: 22_000,
        quote:
          "Microphone and system audio are captured into separate FLAC tracks: ScreenCaptureKit on macOS...",
      },
      {
        conversation_id: DEMO_RECORDINGS[1].conversation_id,
        title: DEMO_RECORDINGS[1].title,
        timestamp_ms: 45_000,
        quote: "Deep dive on SQLite FTS5 indexing and Rust async runtimes.",
      },
    ],
    model: "qwen3:8b",
  };
}
