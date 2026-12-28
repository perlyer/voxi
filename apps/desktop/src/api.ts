import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import {
  buildDemoAskAnswer,
  buildDemoGraph,
  buildDemoState,
  getDemoPreset,
} from "./demo";
import {
  APP_VERSION,
  type AiConfigProposal,
  type AiConnectionCheck,
  type AiSettings,
  type AnalysisPreset,
  type AnnotationsV1,
  type AppSettings,
  type AskAnswer,
  type AskHistoryTurn,
  type AudioInputDevice,
  type DesktopViewState,
  type EntityKind,
  type KnowledgeGraphView,
  type LocalAiProbe,
  type ModelId,
  type ObsidianExportResult,
  type ResultPathKind,
  type ScreenshotEntry,
  type ScreenshotStatus,
  type StorageItem,
  type UpdateCheckResult,
  type WindowsEngineKind,
} from "./model";

const STATE_EVENT = "voxi://state";

let demoViewOverride: DesktopViewState | null = null;
let demoRevisionSeq = 1;

export function getState(): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    if (demoViewOverride === null) {
      demoViewOverride = buildDemoState(demo, 0);
    }
    return Promise.resolve(demoViewOverride);
  }
  return invoke<DesktopViewState>("get_state");
}

export function startRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("start_recording");
}

export function stopRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("stop_recording");
}

export function reTranscribe(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("re_transcribe", { conversationId });
}

export function analyzeRecording(
  conversationId: string,
  preset?: AnalysisPreset | null,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("analyze_recording", {
    conversationId,
    preset: typeof preset === "string" ? preset : null,
  });
}

export function runAiTemplates(
  conversationId: string,
  templateIds: string[],
  customPrompt?: string | null,
  customTitle?: string | null,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("run_ai_templates", {
    conversationId,
    templateIds,
    customPrompt: customPrompt ?? null,
    customTitle: customTitle ?? null,
  });
}

export function deleteAiNote(
  conversationId: string,
  noteId: string,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("delete_ai_note", {
    conversationId,
    noteId,
  });
}

export function exportAiNotes(
  conversationId: string,
  targetDir?: string | null,
): Promise<string> {
  if (getDemoPreset() !== null) {
    return Promise.resolve("/Users/demo/Projects/meetings/2026-12-16 - Demo");
  }
  return invoke<string>("export_ai_notes", {
    conversationId,
    targetDir: targetDir ?? null,
  });
}

export function proposeAiConfig(
  instruction: string,
  aiOverride?: AiSettings | null,
): Promise<AiConfigProposal> {
  if (getDemoPreset() !== null) {
    return getState().then((st) => ({
      summary: "Демо-предложение настроек",
      changes: ["Правило «Demo»: шаблоны summary, tasks"],
      actions: [],
      next_settings: st.settings,
    }));
  }
  return invoke<AiConfigProposal>("propose_ai_config", {
    instruction,
    aiOverride: aiOverride ?? null,
  });
}

export function getAiConfigPrompt(uiLanguage?: string): Promise<string> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(
      uiLanguage === "en"
        ? "Configure Voxi directly via `Voxi --mcp`."
        : "Настраивай Voxi напрямую через `Voxi --mcp`.",
    );
  }
  return invoke<string>("get_ai_config_prompt", {
    uiLanguage: uiLanguage ?? null,
  });
}

export function getMcpConfigSnippet(): Promise<string> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(
      JSON.stringify(
        {
          mcpServers: {
            voxi: {
              command: "/Applications/Voxi.app/Contents/MacOS/Voxi",
              args: ["--mcp"],
            },
          },
        },
        null,
        2,
      ),
    );
  }
  return invoke<string>("get_mcp_config_snippet");
}

export function pickExportFolder(): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve("/Users/demo/Projects/meetings");
  }
  return invoke<string | null>("pick_export_folder");
}

export interface ImportedTemplateFile {
  name: string;
  filename: string;
  content: string;
}

export function pickTemplateMarkdown(): Promise<ImportedTemplateFile | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<ImportedTemplateFile | null>("pick_template_markdown");
}

export function cancelAnalysis(): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("cancel_analysis");
}

export function batchAnalyzeUnanalyzed(
  preset?: AnalysisPreset | null,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("batch_analyze_unanalyzed", {
    preset: typeof preset === "string" ? preset : null,
  });
}

export function cancelBatch(): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("cancel_batch");
}

export function renameSpeaker(
  conversationId: string,
  oldSpeaker: string,
  newSpeaker: string,
): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const base = demoViewOverride ?? buildDemoState(demo, 0);
    demoRevisionSeq = Math.max(demoRevisionSeq, base.revision) + 1;
    demoViewOverride = {
      ...base,
      revision: demoRevisionSeq,
      turns: base.turns.map((t) =>
        t.speaker.trim() === oldSpeaker.trim() ? { ...t, speaker: newSpeaker.trim() } : t,
      ),
    };
    return Promise.resolve(demoViewOverride);
  }
  return invoke<DesktopViewState>("rename_speaker", {
    conversationId,
    oldSpeaker,
    newSpeaker,
  });
}

export function startLlamaServer(modelPath: string): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const base = demoViewOverride ?? buildDemoState(demo, 0);
    demoRevisionSeq = Math.max(demoRevisionSeq, base.revision) + 1;
    const modelName =
      modelPath.split(/[\\/]/).pop()?.replace(/\.gguf$/i, "") || "Qwen3-4B";
    demoViewOverride = {
      ...base,
      revision: demoRevisionSeq,
      settings: {
        ...base.settings,
        ai: {
          ...base.settings.ai,
          provider: "local",
          base_url: "http://127.0.0.1:8080/v1",
          model: modelName,
          managed_gguf_path: modelPath,
        },
      },
      llama: base.llama
        ? {
            ...base.llama,
            running: true,
            active_model_path: modelPath,
            active_model_name: modelName,
            base_url: "http://127.0.0.1:8080/v1",
          }
        : undefined,
    };
    return Promise.resolve(demoViewOverride);
  }
  return invoke<DesktopViewState>("start_llama_server", { modelPath });
}

export function stopLlamaServer(): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const base = demoViewOverride ?? buildDemoState(demo, 0);
    demoRevisionSeq = Math.max(demoRevisionSeq, base.revision) + 1;
    demoViewOverride = {
      ...base,
      revision: demoRevisionSeq,
      llama: base.llama
        ? {
            ...base.llama,
            running: false,
            active_model_path: null,
            active_model_name: null,
            base_url: null,
          }
        : undefined,
    };
    return Promise.resolve(demoViewOverride);
  }
  return invoke<DesktopViewState>("stop_llama_server");
}

export function downloadLlamaModel(modelId: string): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("download_llama_model", { modelId });
}

export function testAiConnection(ai: AiSettings): Promise<AiConnectionCheck> {
  if (getDemoPreset() !== null) {
    const url = ai.base_url.toLowerCase();
    const models = url.includes("openrouter")
      ? [
          "google/gemini-2.5-flash",
          "anthropic/claude-sonnet-4",
          "openai/gpt-4.1-mini",
          "deepseek/deepseek-chat-v3-0324",
        ]
      : url.includes("anthropic")
        ? [
            "claude-sonnet-4-20250514",
            "claude-3-7-sonnet-latest",
            "claude-3-5-haiku-latest",
          ]
        : url.includes("generativelanguage")
          ? ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"]
          : url.includes("deepseek")
            ? ["deepseek-chat", "deepseek-reasoner"]
            : ["qwen3:8b", "qwen3:14b", "gemma3:12b", "vikhr-yandexgpt-5-lite-8b-it"];
    return Promise.resolve({
      ok: true,
      message: `Connected (${models.length} models available)`,
      models,
    });
  }
  return invoke<AiConnectionCheck>("test_ai_connection", { ai });
}

export function probeLocalAiServers(): Promise<LocalAiProbe[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([
      {
        id: "ollama",
        base_url: "http://127.0.0.1:11434/v1",
        available: true,
        models: ["qwen3:8b", "qwen3:14b", "gemma3:12b"],
      },
      {
        id: "lm_studio",
        base_url: "http://127.0.0.1:1234/v1",
        available: false,
        models: [],
      },
      {
        id: "llama_server",
        base_url: "http://127.0.0.1:8080/v1",
        available: false,
        models: [],
      },
      {
        id: "vllm",
        base_url: "http://127.0.0.1:8000/v1",
        available: false,
        models: [],
      },
    ]);
  }
  return invoke<LocalAiProbe[]>("probe_local_ai_servers");
}

export function getDefaultMicrophone(): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve("MacBook Pro Microphone");
  }
  return invoke<string | null>("get_default_microphone");
}

export function listAudioInputs(): Promise<AudioInputDevice[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([
      { id: "builtin-mic", name: "MacBook Pro Microphone", is_default: true, is_bluetooth: false },
      { id: "airpods-mic", name: "AirPods Pro", is_default: false, is_bluetooth: true },
    ]);
  }
  return invoke<AudioInputDevice[]>("list_audio_inputs");
}

export function importAudioFiles(paths: string[]): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("import_audio_files", { paths });
}

export function pickAndImportAudioFiles(): Promise<DesktopViewState | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<DesktopViewState | null>("pick_and_import_audio_files");
}

export function pickCustomGgufModel(): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<string | null>("pick_custom_gguf_model");
}

export function unloadAsrModel(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("unload_asr_model");
}

export function selectRecording(conversationId: string): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("select_recording", { conversationId });
}

export function renameRecording(
  conversationId: string,
  title: string | null,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("rename_recording", {
    conversationId,
    title,
  });
}

export function deleteRecording(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("delete_recording", { conversationId });
}

export function copyTranscript(conversationId?: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_transcript", {
    conversationId: typeof conversationId === "string" ? conversationId : null,
  });
}

export function copyAnalysis(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_analysis");
}

export function copyFullNote(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_full_note");
}

export function copyResultPath(kind: ResultPathKind): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_result_path", { kind });
}

export function openResultFolder(conversationId?: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("open_result_folder", {
    conversationId: typeof conversationId === "string" ? conversationId : null,
  });
}

export function updateSettings(settings: AppSettings): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const base = demoViewOverride ?? buildDemoState(demo, 0);
    demoRevisionSeq = Math.max(demoRevisionSeq, base.revision) + 1;
    demoViewOverride = {
      ...base,
      revision: demoRevisionSeq,
      engine: {
        ...base.engine,
        active_model_installed: base.engine.installed_models.includes(
          settings.model_id,
        ),
      },
      settings,
    };
    return Promise.resolve(demoViewOverride);
  }
  return invoke<DesktopViewState>("update_settings", { settings });
}

export function downloadModel(modelId: ModelId): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_model", { modelId });
}

export function downloadEngine(kind: WindowsEngineKind): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_engine", { kind });
}

export function downloadSherpaEngine(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_sherpa_engine");
}

export function getStorageUsage(): Promise<StorageItem[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([
      {
        id: "model:large_v3_turbo",
        kind: "model",
        label: "Large v3 Turbo",
        bytes: 574 * 1024 * 1024,
        active: true,
      },
      {
        id: "model:base",
        kind: "model",
        label: "Base",
        bytes: 148 * 1024 * 1024,
        active: false,
      },
      {
        id: "model:podlodka_turbo_ru",
        kind: "model",
        label: "Podlodka Turbo RU",
        bytes: 834 * 1024 * 1024,
        active: false,
      },
      {
        id: "engine:sherpa",
        kind: "engine",
        label: "sherpa-onnx (GigaAM)",
        bytes: 21 * 1024 * 1024,
        active: false,
      },
      {
        id: "cache:spool",
        kind: "cache",
        label: "Temp cache & spool",
        bytes: 12 * 1024 * 1024,
        active: false,
      },
    ]);
  }
  return invoke<StorageItem[]>("get_storage_usage");
}

export function deleteStorageItems(itemIds: string[]): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("delete_storage_items", { itemIds });
}

export function cancelDownload(): Promise<void> {
  return invoke<void>("cancel_download");
}

export function checkPreflight(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("check_preflight");
}

export function copyDiagnostics(): Promise<void> {
  return invoke<void>("copy_diagnostics");
}

export function openPermissionSettings(kind: "microphone" | "screen_recording"): Promise<void> {
  return invoke<void>("open_permission_settings", { kind });
}

export function checkUpdates(): Promise<UpdateCheckResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({
      current_version: APP_VERSION,
      latest_version: APP_VERSION,
      update_available: false,
      release_url: "https://github.com/perlyer/Voxi/releases",
      notes: null,
      error: null,
      download_url: null,
      asset_name: null,
      asset_size: null,
      sha256_url: null,
      can_auto_install: false,
    });
  }
  return invoke<UpdateCheckResult>("check_updates");
}

export function installUpdate(
  downloadUrl: string,
  assetName: string,
  sha256Url?: string | null,
): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("install_update", {
    downloadUrl,
    assetName,
    sha256Url: sha256Url ?? null,
  });
}

export function openExternalUrl(url: string): Promise<void> {
  if (getDemoPreset() !== null) {
    window.open(url, "_blank", "noopener,noreferrer");
    return Promise.resolve();
  }
  return invoke<void>("open_external_url", { url });
}

export function getKnowledgeGraph(
  query?: string,
  entityKind?: EntityKind | null,
): Promise<KnowledgeGraphView> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(buildDemoGraph(query, entityKind));
  }
  return invoke<KnowledgeGraphView>("get_knowledge_graph", {
    query: query?.trim() ? query.trim() : null,
    entityKind: entityKind ?? null,
  });
}

export function askVoxi(
  question: string,
  scopeConversationId: string | null,
  history: AskHistoryTurn[],
): Promise<AskAnswer> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(buildDemoAskAnswer(question));
  }
  return invoke<AskAnswer>("ask_voxi", {
    question,
    scopeConversationId,
    history,
  });
}

export function exportObsidian(
  targetDir: string | null,
  conversationId: string | null,
): Promise<ObsidianExportResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({
      output_dir: targetDir?.trim() || "~/Library/Application Support/io.github.perlyer.voxi/obsidian-export",
      exported_calls: conversationId ? 1 : 4,
      exported_tasks: conversationId ? 2 : 4,
    });
  }
  return invoke<ObsidianExportResult>("export_obsidian", {
    targetDir: targetDir?.trim() ? targetDir.trim() : null,
    conversationId,
  });
}

export function captureScreenshotNow(): Promise<ScreenshotEntry> {
  return invoke<ScreenshotEntry>("capture_screenshot_now");
}

export function toggleScreenCapturePause(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("toggle_screen_capture_pause");
}

export function updateScreenshotAnnotations(
  conversationId: string,
  screenshotId: string,
  annotations: AnnotationsV1,
  caption: string | null,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("update_screenshot_annotations", {
    conversationId,
    screenshotId,
    annotations,
    caption,
  });
}

export function setScreenshotStatus(
  conversationId: string,
  screenshotId: string,
  status: ScreenshotStatus,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("set_screenshot_status", {
    conversationId,
    screenshotId,
    status,
  });
}

export function deleteScreenshot(
  conversationId: string,
  screenshotId: string,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("delete_screenshot", {
    conversationId,
    screenshotId,
  });
}

export function copyScreenshotImage(
  conversationId: string,
  screenshotId: string,
): Promise<void> {
  return invoke<void>("copy_screenshot_image", {
    conversationId,
    screenshotId,
  });
}

export interface LiveScreenshotContext {
  screenshot: ScreenshotEntry;
  audio_base_url: string | null;
  ui_language: string;
}

export function openQuickAnnotateHud(): Promise<void> {
  return invoke<void>("open_quick_annotate_hud");
}

export function getLiveScreenshotContext(
  conversationId: string,
  screenshotId: string,
): Promise<LiveScreenshotContext> {
  return invoke<LiveScreenshotContext>("get_live_screenshot_context", {
    conversationId,
    screenshotId,
  });
}

export function saveLiveScreenshotAnnotations(
  conversationId: string,
  screenshotId: string,
  annotations: AnnotationsV1,
  caption: string | null,
): Promise<void> {
  return invoke<void>("save_live_screenshot_annotations", {
    conversationId,
    screenshotId,
    annotations,
    caption,
  });
}

export function analyzeScreenshotVisual(
  conversationId: string,
  screenshotId: string,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("analyze_screenshot_visual", {
    conversationId,
    screenshotId,
  });
}

export function subscribeState(
  onState: (raw: DesktopViewState) => void,
): Promise<UnlistenFn> {
  const demo = getDemoPreset();
  if (demo === "recording") {
    let tick = 1;
    const id = window.setInterval(() => {
      onState(buildDemoState("recording", tick++));
    }, 100);
    return Promise.resolve(() => window.clearInterval(id));
  }
  if (demo !== null) {
    return Promise.resolve(() => {});
  }
  return listen<DesktopViewState>(STATE_EVENT, (event) => {
    onState(event.payload);
  });
}
