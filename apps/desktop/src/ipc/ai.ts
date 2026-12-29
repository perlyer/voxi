import { getState } from "./recording";
import { updateDemoState } from "./demoState";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { buildDemoAskAnswer, getDemoPreset } from "../demo";
import type {
  AiConfigProposal,
  AiConnectionCheck,
  AiSettings,
  AnalysisPreset,
  AskAnswer,
  AskChunkPayload,
  AskHistoryTurn,
  AskScope,
  AskSessionDetail,
  AskSessionSummary,
  DesktopViewState,
  LocalAiProbe,
  ObsidianExportResult,
  } from "../model";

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


export function updateAiNote(
  conversationId: string,
  noteId: string,
  markdown: string,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("update_ai_note", {
    conversationId,
    noteId,
    markdown,
  });
}


export function enhanceUserNotes(
  conversationId: string,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("enhance_user_notes", {
    conversationId,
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


export function startLlamaServer(modelPath: string): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const modelName =
      modelPath.split(/[\\/]/).pop()?.replace(/\.gguf$/i, "") || "Qwen3-4B";
    return Promise.resolve(updateDemoState(demo, (base) => ({ ...base, settings: {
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
        : undefined, })));
  }
  return invoke<DesktopViewState>("start_llama_server", { modelPath });
}


export function stopLlamaServer(): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(updateDemoState(demo, (base) => ({ ...base, llama: base.llama
        ? {
            ...base.llama,
            running: false,
            active_model_path: null,
            active_model_name: null,
            base_url: null,
          }
        : undefined, })));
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


export function askVoxi(
  question: string,
  scopeConversationId: string | null,
  history: AskHistoryTurn[],
  options?: {
    scope?: AskScope | null;
    sessionId?: string | null;
    requestId?: string | null;
  },
): Promise<AskAnswer> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(buildDemoAskAnswer(question));
  }
  return invoke<AskAnswer>("ask_voxi", {
    question,
    scopeConversationId,
    scope: options?.scope ?? null,
    sessionId: options?.sessionId ?? null,
    requestId: options?.requestId ?? null,
    history,
  });
}

export function subscribeAskChunk(
  handler: (payload: AskChunkPayload) => void,
): Promise<UnlistenFn> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(() => {});
  }
  return listen<AskChunkPayload>("voxi://ask-chunk", (event) => {
    handler(event.payload);
  });
}

export function cancelAsk(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("cancel_ask");
}

export function listAskSessions(): Promise<AskSessionSummary[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([]);
  }
  return invoke<AskSessionSummary[]>("list_ask_sessions");
}

export function getAskSession(sessionId: string): Promise<AskSessionDetail> {
  return invoke<AskSessionDetail>("get_ask_session", { sessionId });
}

export function deleteAskSession(sessionId: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("delete_ask_session", { sessionId });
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

