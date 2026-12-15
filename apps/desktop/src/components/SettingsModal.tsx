import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import {
  checkUpdates,
  deleteStorageItems,
  getStorageUsage,
  installUpdate,
  openExternalUrl,
  probeLocalAiServers,
  testAiConnection,
} from "../api";
import { getStrings } from "../i18n";
import {
  ASR_MODELS,
  DEFAULT_SCREEN_CAPTURE_SETTINGS,
  defaultModelForEngine,
  formatStorageSize,
  modelsForEngine,
  type AiConnectionCheck,
  type AiProvider,
  type AiProviderProfile,
  type AiSettings,
  type AnalysisPreset,
  type AppSettings,
  type AsrEngine,
  type BackendMode,
  type CaptureScope,
  type DesktopViewState,
  type LocalAiProbe,
  type ModelId,
  type ScreenCaptureMode,
  type ScreenCaptureSettings,
  type StorageItem,
  type TranscriptionMode,
  type UpdateCheckResult,
  type WindowsEngineKind,
} from "../model";
import {
  IconCheck,
  IconClaude,
  IconClose,
  IconDeepSeek,
  IconGemini,
  IconGitHub,
  IconGroq,
  IconKeyboard,
  IconLlamaCpp,
  IconLmStudio,
  IconMic,
  IconMistral,
  IconMonitor,
  IconOllama,
  IconOpenAi,
  IconOpenRouter,
  IconRefresh,
  IconSber,
  IconShield,
  IconSliders,
  IconSparkles,
  IconTrash,
  IconVllm,
  IconXai,
} from "./icons";
import { SelectMenu } from "./SelectMenu";

export type SettingsCategory =
  | "speech"
  | "screen"
  | "ai"
  | "shortcuts"
  | "general"
  | "system";

const MAC_KEY_SYMBOLS = new Set(["⌘", "⇧", "⌥", "⌃", "←", "→"]);

function KeyCombo({ keys }: { keys: readonly string[] }) {
  return (
    <span className="key-combo">
      {keys.map((k, idx) => {
        const isSym = MAC_KEY_SYMBOLS.has(k);
        const isWide = k.length > 2;
        return (
          <kbd
            key={`${k}-${idx}`}
            className={`keycap${isSym ? " keycap--sym" : ""}${isWide ? " keycap--wide" : ""}`}
          >
            {k}
          </kbd>
        );
      })}
    </span>
  );
}

const CUSTOM_AI_MODEL_VALUE = "__voxi_custom_model__";
const VOXI_GITHUB_URL = "https://github.com/perlyer/Voxi";
const ANALYSIS_PRESET_ORDER: readonly AnalysisPreset[] = [
  "auto",
  "daily",
  "one_on_one",
  "client",
  "interview",
];

export interface AiPreset {
  label: string;
  base_url: string;
  model: string;
  icon?: ReactNode;
  recommendedModels: readonly string[];
}

export const AI_PRESETS: Record<Exclude<AiProvider, "disabled">, readonly AiPreset[]> = {
  local: [
    {
      label: "Ollama",
      base_url: "http://127.0.0.1:11434/v1",
      model: "qwen3:8b",
      icon: <IconOllama />,
      recommendedModels: [
        "qwen3:8b",
        "qwen3:14b",
        "gemma3:12b",
        "vikhr-yandexgpt-5-lite-8b-it",
        "t-lite-it-1.0",
        "qwen2.5:7b",
      ],
    },
    {
      label: "LM Studio",
      base_url: "http://127.0.0.1:1234/v1",
      model: "qwen3-8b",
      icon: <IconLmStudio />,
      recommendedModels: [
        "qwen3-8b",
        "qwen3-14b",
        "gemma-3-12b-it",
        "vikhr-yandexgpt-5-lite-8b-it",
      ],
    },
    {
      label: "llama-server",
      base_url: "http://127.0.0.1:8080/v1",
      model: "Qwen3-8B-Q6_K",
      icon: <IconLlamaCpp />,
      recommendedModels: [
        "Qwen3-8B-Q6_K",
        "Qwen3-14B-Q4_K_M",
        "Vikhr-YandexGPT-5-Lite-8B-it-Q6_K",
        "T-lite-it-1.0-Q6_K",
      ],
    },
    {
      label: "vLLM",
      base_url: "http://127.0.0.1:8000/v1",
      model: "Qwen/Qwen3-8B",
      icon: <IconVllm />,
      recommendedModels: [
        "Qwen/Qwen3-8B",
        "Qwen/Qwen3-14B",
        "google/gemma-3-12b-it",
      ],
    },
  ],
  cloud: [
    {
      label: "OpenRouter",
      base_url: "https://openrouter.ai/api/v1",
      model: "google/gemini-2.5-flash",
      icon: <IconOpenRouter />,
      recommendedModels: [
        "google/gemini-2.5-flash",
        "anthropic/claude-sonnet-4",
        "openai/gpt-4.1-mini",
        "deepseek/deepseek-chat-v3-0324",
        "qwen/qwen3-32b",
      ],
    },
    {
      label: "OpenAI",
      base_url: "https://api.openai.com/v1",
      model: "gpt-4.1-mini",
      icon: <IconOpenAi />,
      recommendedModels: ["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini", "o4-mini"],
    },
    {
      label: "Claude",
      base_url: "https://api.anthropic.com/v1",
      model: "claude-sonnet-4-20250514",
      icon: <IconClaude />,
      recommendedModels: [
        "claude-sonnet-4-20250514",
        "claude-3-7-sonnet-latest",
        "claude-3-5-haiku-latest",
      ],
    },
    {
      label: "Gemini",
      base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
      model: "gemini-2.5-flash",
      icon: <IconGemini />,
      recommendedModels: [
        "gemini-2.5-flash",
        "gemini-2.5-pro",
        "gemini-2.0-flash",
      ],
    },
    {
      label: "DeepSeek",
      base_url: "https://api.deepseek.com/v1",
      model: "deepseek-chat",
      icon: <IconDeepSeek />,
      recommendedModels: ["deepseek-chat", "deepseek-reasoner"],
    },
    {
      label: "xAI",
      base_url: "https://api.x.ai/v1",
      model: "grok-3-mini",
      icon: <IconXai />,
      recommendedModels: ["grok-3-mini", "grok-3", "grok-2-latest"],
    },
    {
      label: "Groq",
      base_url: "https://api.groq.com/openai/v1",
      model: "llama-3.3-70b-versatile",
      icon: <IconGroq />,
      recommendedModels: [
        "llama-3.3-70b-versatile",
        "qwen/qwen3-32b",
        "meta-llama/llama-4-scout-17b-16e-instruct",
      ],
    },
    {
      label: "Mistral",
      base_url: "https://api.mistral.ai/v1",
      model: "mistral-small-latest",
      icon: <IconMistral />,
      recommendedModels: [
        "mistral-small-latest",
        "mistral-medium-latest",
        "mistral-large-latest",
      ],
    },
  ],
};

export function findAiPreset(
  provider: AiProvider,
  baseUrl: string,
): AiPreset | undefined {
  if (provider === "disabled") return undefined;
  const normalized = baseUrl.trim().replace(/\/+$/, "").toLowerCase();
  return AI_PRESETS[provider].find(
    (preset) => preset.base_url.replace(/\/+$/, "").toLowerCase() === normalized,
  );
}

export function aiProfileKey(provider: AiProvider, baseUrl: string): string {
  if (provider === "disabled") return "disabled";
  const matched = findAiPreset(provider, baseUrl);
  if (matched) {
    return `${provider}:${matched.label.toLowerCase().replace(/[^a-z0-9]+/g, "_")}`;
  }
  return `${provider}:custom`;
}

export function recordRecentModel(
  recent: readonly string[] | undefined,
  model: string,
): string[] {
  const trimmed = model.trim();
  const prev = (recent ?? []).filter((m) => m.trim() !== "");
  if (!trimmed) return prev.slice(0, 8);
  return [trimmed, ...prev.filter((m) => m !== trimmed)].slice(0, 8);
}

function withSnapshottedProfile(
  ai: AiSettings,
  extraModels?: readonly string[],
): Record<string, AiProviderProfile> {
  const profiles: Record<string, AiProviderProfile> = {
    ...(ai.profiles ?? {}),
  };
  if (ai.provider === "disabled") {
    return profiles;
  }
  const key = aiProfileKey(ai.provider, ai.base_url);
  const prev = profiles[key];
  profiles[key] = {
    base_url: ai.base_url,
    model: ai.model,
    api_key: ai.api_key,
    cached_models:
      extraModels && extraModels.length > 0
        ? Array.from(new Set(extraModels.map((m) => m.trim()).filter(Boolean)))
        : (prev?.cached_models ?? []),
  };
  return profiles;
}

function sherpaEstimatedSizeMb(platform: string): number {
  if (platform === "windows") return 30;
  if (platform === "linux") return 27;
  return 20;
}

export interface SettingsModalProps {
  view: DesktopViewState;
  pendingDownload: boolean;
  initialCategory?: SettingsCategory;
  initialUpdateInfo?: UpdateCheckResult | null;
  onUpdateChecked?: (info: UpdateCheckResult) => void;
  onClose: () => void;
  onSaveSettings: (settings: AppSettings) => Promise<boolean | void>;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
  onDeleteStorageItems?: (itemIds: string[]) => Promise<boolean | void>;
  onCancelDownload: () => void;
  onCheckPreflight: () => void;
  onCopyDiagnostics: () => void;
  onOpenOnboarding?: () => void;
  onStartLlamaServer?: (modelPath: string) => Promise<boolean | void>;
  onStopLlamaServer?: () => void;
  onDownloadLlamaModel?: (modelId: string) => void;
}

export function SettingsModal({
  view,
  pendingDownload,
  initialCategory = "speech",
  initialUpdateInfo = null,
  onUpdateChecked,
  onClose,
  onSaveSettings,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
  onDeleteStorageItems,
  onCancelDownload,
  onCheckPreflight,
  onCopyDiagnostics,
  onOpenOnboarding,
  onStartLlamaServer,
  onStopLlamaServer,
  onDownloadLlamaModel,
}: SettingsModalProps) {
  const [category, setCategory] = useState<SettingsCategory>(initialCategory);

  useEffect(() => {
    setCategory(initialCategory);
  }, [initialCategory]);
  const [draft, setDraft] = useState<AppSettings>(() => ({
    ...view.settings,
    asr_engine: view.settings.asr_engine ?? "whisper",
    screen_capture: {
      ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
      ...(view.settings.screen_capture ?? {}),
    },
  }));
  const [vocabText, setVocabText] = useState(
    view.settings.custom_vocabulary.join(", "),
  );
  const [excludedApps, setExcludedApps] = useState<string[]>(
    () =>
      view.settings.screen_capture?.excluded_apps ??
      DEFAULT_SCREEN_CAPTURE_SETTINGS.excluded_apps,
  );
  const [excludedAppInput, setExcludedAppInput] = useState("");
  const [aiCheck, setAiCheck] = useState<AiConnectionCheck | null>(null);
  const [testingAi, setTestingAi] = useState(false);
  const [startingLlama, setStartingLlama] = useState(false);
  const [showLocalApiKey, setShowLocalApiKey] = useState(
    () => view.settings.ai.api_key.trim() !== "",
  );
  const [customAiModelMode, setCustomAiModelMode] = useState(false);
  const [localProbes, setLocalProbes] = useState<LocalAiProbe[]>([]);
  const [autoPickedModel, setAutoPickedModel] = useState<string | null>(null);

  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateRestarting, setUpdateRestarting] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(
    initialUpdateInfo,
  );
  const [updateError, setUpdateError] = useState<string | null>(null);

  useEffect(() => {
    if (initialUpdateInfo !== null && updateInfo === null) {
      setUpdateInfo(initialUpdateInfo);
    }
  }, [initialUpdateInfo, updateInfo]);

  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupLoading, setCleanupLoading] = useState(false);
  const [storageItems, setStorageItems] = useState<StorageItem[]>([]);
  const [selectedCleanupIds, setSelectedCleanupIds] = useState<string[]>([]);
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const [deletingStorage, setDeletingStorage] = useState(false);
  const [cleanupError, setCleanupError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const aiTestSeqRef = useRef(0);
  const autoFetchTimerRef = useRef<number | null>(null);
  const probedLocalUrlsRef = useRef<Set<string>>(new Set());
  const lastProviderKeyRef = useRef<Partial<Record<AiProvider, string>>>({});
  const draftAiRef = useRef(draft.ai);
  draftAiRef.current = draft.ai;
  const prevSyncedRef = useRef({
    model_id: view.settings.model_id,
    asr_engine: view.settings.asr_engine ?? "whisper",
    managed_gguf_path: view.settings.ai.managed_gguf_path,
  });

  useEffect(() => {
    const nextEngine = view.settings.asr_engine ?? "whisper";
    const prev = prevSyncedRef.current;
    const modelChanged = view.settings.model_id !== prev.model_id;
    const engineChanged = nextEngine !== prev.asr_engine;
    const ggufChanged =
      view.settings.ai.managed_gguf_path !== prev.managed_gguf_path;
    if (!modelChanged && !engineChanged && !ggufChanged) return;
    prevSyncedRef.current = {
      model_id: view.settings.model_id,
      asr_engine: nextEngine,
      managed_gguf_path: view.settings.ai.managed_gguf_path,
    };
    setDraft((current) => ({
      ...current,
      ...(modelChanged ? { model_id: view.settings.model_id } : {}),
      ...(engineChanged ? { asr_engine: nextEngine } : {}),
      ...(ggufChanged
        ? {
            ai: {
              ...current.ai,
              managed_gguf_path: view.settings.ai.managed_gguf_path,
            },
          }
        : {}),
    }));
  }, [
    view.settings.model_id,
    view.settings.asr_engine,
    view.settings.ai.managed_gguf_path,
  ]);

  const updateAi = (patch: Partial<AiSettings>) => {
    const endpointChanged =
      patch.provider !== undefined ||
      patch.base_url !== undefined ||
      patch.api_key !== undefined;
    if (endpointChanged) {
      aiTestSeqRef.current += 1;
      if (autoFetchTimerRef.current !== null) {
        window.clearTimeout(autoFetchTimerRef.current);
        autoFetchTimerRef.current = null;
      }
      setTestingAi(false);
      setAiCheck(null);
      setAutoPickedModel(null);
    }
    setDraft((prev) => ({
      ...prev,
      ai: {
        ...prev.ai,
        ...patch,
      },
    }));
  };

  const selectAiProvider = (provider: AiProvider) => {
    setCustomAiModelMode(false);
    setAutoPickedModel(null);
    aiTestSeqRef.current += 1;
    if (autoFetchTimerRef.current !== null) {
      window.clearTimeout(autoFetchTimerRef.current);
      autoFetchTimerRef.current = null;
    }
    setTestingAi(false);
    setAiCheck(null);
    const currentAi = draftAiRef.current;
    if (currentAi.provider !== "disabled") {
      lastProviderKeyRef.current[currentAi.provider] = aiProfileKey(
        currentAi.provider,
        currentAi.base_url,
      );
    }
    setDraft((prev) => {
      const profiles = withSnapshottedProfile(prev.ai);
      if (provider === "disabled") {
        return {
          ...prev,
          ai: {
            ...prev.ai,
            provider,
            profiles,
          },
        };
      }
      const nextPreset = AI_PRESETS[provider][0];
      const preferredKey =
        lastProviderKeyRef.current[provider] ??
        aiProfileKey(provider, nextPreset.base_url);
      const restored =
        profiles[preferredKey] ??
        profiles[aiProfileKey(provider, nextPreset.base_url)];
      const nextUrl =
        restored?.base_url ||
        (prev.ai.provider !== provider ? nextPreset.base_url : prev.ai.base_url);
      return {
        ...prev,
        ai: {
          ...prev.ai,
          provider,
          base_url: nextUrl,
          model: restored?.model || nextPreset.model,
          api_key: restored?.api_key ?? "",
          profiles,
        },
      };
    });
  };

  const selectAsrEngine = (nextEngine: AsrEngine) => {
    const currentEngine: AsrEngine = draft.asr_engine ?? "whisper";
    if (currentEngine === nextEngine) return;
    const savedForNext = draft.engine_models?.[nextEngine];
    const savedInstalled =
      savedForNext !== undefined &&
      view.engine.installed_models.includes(savedForNext) &&
      ASR_MODELS.find((m) => m.id === savedForNext)?.engine === nextEngine;
    const installedForEngine = view.engine.installed_models.find(
      (id) => ASR_MODELS.find((m) => m.id === id)?.engine === nextEngine,
    );
    const currentMatches =
      ASR_MODELS.find((m) => m.id === draft.model_id)?.engine === nextEngine;
    const nextModel = currentMatches
      ? draft.model_id
      : savedInstalled
        ? savedForNext
        : (installedForEngine ?? defaultModelForEngine(nextEngine));
    setDraft((prev) => ({
      ...prev,
      asr_engine: nextEngine,
      model_id: nextModel,
      engine_models: {
        ...(prev.engine_models ?? {}),
        [currentEngine]: prev.model_id,
      },
    }));
  };

  const executeAiCheck = async (targetAi: AiSettings) => {
    if (autoFetchTimerRef.current !== null) {
      window.clearTimeout(autoFetchTimerRef.current);
      autoFetchTimerRef.current = null;
    }
    const seq = ++aiTestSeqRef.current;
    setTestingAi(true);
    setAiCheck(null);
    try {
      const res = await Promise.resolve(testAiConnection(targetAi));
      if (!res || seq !== aiTestSeqRef.current) return;
      setAiCheck(res);
      if (res.ok && res.models.length > 0) {
        const curAi = draftAiRef.current;
        const shouldAutoPick =
          !customAiModelMode &&
          ((curAi.provider === "local" && !res.models.includes(curAi.model)) ||
            curAi.model.trim() === "");
        const pickedModel = shouldAutoPick ? res.models[0] : null;
        if (pickedModel) {
          setAutoPickedModel(pickedModel);
        }
        setDraft((prev) => {
          const profiles = withSnapshottedProfile(prev.ai, res.models);
          const nextModel = pickedModel ?? prev.ai.model;
          if (pickedModel) {
            profiles[aiProfileKey(prev.ai.provider, prev.ai.base_url)] = {
              base_url: prev.ai.base_url,
              model: nextModel,
              api_key: prev.ai.api_key,
              cached_models: res.models,
            };
          }
          return {
            ...prev,
            ai: {
              ...prev.ai,
              model: nextModel,
              profiles,
            },
          };
        });
      }
    } catch (err) {
      if (seq === aiTestSeqRef.current) {
        setAiCheck({
          ok: false,
          message: err instanceof Error ? err.message : String(err),
          models: [],
        });
      }
    } finally {
      if (seq === aiTestSeqRef.current) {
        setTestingAi(false);
      }
    }
  };

  const runAiTest = () => executeAiCheck(draft.ai);

  useEffect(() => {
    if (category !== "ai") return;
    let cancelled = false;
    void Promise.resolve(probeLocalAiServers())
      .then((probes) => {
        if (cancelled || !Array.isArray(probes)) return;
        setLocalProbes(probes);
        const reachableWithModels = probes.filter((p) => p.available);
        if (reachableWithModels.length === 0) return;

        for (const p of reachableWithModels) {
          if (p.models.length > 0) {
            probedLocalUrlsRef.current.add(
              p.base_url.replace(/\/+$/, "").toLowerCase(),
            );
          }
        }

        const curAi = draftAiRef.current;
        const activeNorm = curAi.base_url
          .trim()
          .replace(/\/+$/, "")
          .toLowerCase();
        const activeProbe = reachableWithModels.find(
          (p) => p.base_url.replace(/\/+$/, "").toLowerCase() === activeNorm,
        );
        let pickedForActive: string | null = null;
        if (
          curAi.provider === "local" &&
          activeProbe &&
          activeProbe.models.length > 0
        ) {
          setAiCheck((cur) =>
            cur ?? {
              ok: true,
              message: `Connected (${activeProbe.models.length} models available)`,
              models: activeProbe.models,
            },
          );
          if (!activeProbe.models.includes(curAi.model)) {
            pickedForActive = activeProbe.models[0];
            setAutoPickedModel(pickedForActive);
          }
        }

        setDraft((prev) => {
          const nextProfiles: Record<string, AiProviderProfile> = {
            ...(prev.ai.profiles ?? {}),
          };
          for (const probe of reachableWithModels) {
            if (probe.models.length === 0) continue;
            const key = aiProfileKey("local", probe.base_url);
            const existing = nextProfiles[key];
            nextProfiles[key] = {
              base_url: probe.base_url,
              model:
                existing?.model && probe.models.includes(existing.model)
                  ? existing.model
                  : probe.models[0],
              api_key: existing?.api_key ?? "",
              cached_models: probe.models,
            };
          }
          return {
            ...prev,
            ai: {
              ...prev.ai,
              ...(pickedForActive ? { model: pickedForActive } : {}),
              profiles: nextProfiles,
            },
          };
        });
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [category]);

  useEffect(() => {
    if (category !== "ai") return;
    if (autoFetchTimerRef.current !== null) {
      window.clearTimeout(autoFetchTimerRef.current);
      autoFetchTimerRef.current = null;
    }
    const provider = draft.ai.provider;
    const baseUrl = draft.ai.base_url.trim();
    const apiKey = draft.ai.api_key.trim();
    if (provider === "disabled" || !/^https?:\/\//i.test(baseUrl)) return;
    const normUrl = baseUrl.replace(/\/+$/, "").toLowerCase();
    if (provider === "local" && probedLocalUrlsRef.current.has(normUrl)) {
      return;
    }
    if (provider === "cloud" && apiKey.length < 8) {
      return;
    }
    const delayMs = provider === "local" ? 450 : 650;
    autoFetchTimerRef.current = window.setTimeout(() => {
      autoFetchTimerRef.current = null;
      void executeAiCheck(draftAiRef.current);
    }, delayMs);
    return () => {
      if (autoFetchTimerRef.current !== null) {
        window.clearTimeout(autoFetchTimerRef.current);
        autoFetchTimerRef.current = null;
      }
    };
  }, [category, draft.ai.provider, draft.ai.base_url, draft.ai.api_key]);

  const llamaStatus = view.llama;
  const effectiveGgufPath =
    (draft.ai.managed_gguf_path ?? "").trim() ||
    llamaStatus?.active_model_path ||
    llamaStatus?.installed_models[0]?.path ||
    "";

  const handleStartLlama = async () => {
    if (!onStartLlamaServer || !effectiveGgufPath) return;
    setStartingLlama(true);
    const nextBaseUrl = llamaStatus?.base_url ?? "http://127.0.0.1:8080/v1";
    try {
      const ok = await onStartLlamaServer(effectiveGgufPath);
      if (ok !== false) {
        probedLocalUrlsRef.current.delete(
          nextBaseUrl.replace(/\/+$/, "").toLowerCase(),
        );
        updateAi({
          provider: "local",
          base_url: nextBaseUrl,
          managed_gguf_path: effectiveGgufPath,
        });
      }
    } catch {
      // Errors are surfaced by parent state actionError.
    } finally {
      setStartingLlama(false);
    }
  };

  const runUpdateCheck = async () => {
    setCheckingUpdates(true);
    setUpdateError(null);
    try {
      const res = await checkUpdates();
      setUpdateInfo(res);
      onUpdateChecked?.(res);
    } catch (err) {
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      setCheckingUpdates(false);
    }
  };

  const updateBlockedBySession =
    view.recording !== null || view.processing !== null;

  const runInstallUpdate = async () => {
    if (
      !updateInfo?.download_url ||
      !updateInfo.asset_name ||
      updateBlockedBySession ||
      installingUpdate ||
      updateRestarting
    ) {
      return;
    }
    setInstallingUpdate(true);
    setUpdateError(null);
    try {
      await installUpdate(
        updateInfo.download_url,
        updateInfo.asset_name,
        updateInfo.sha256_url ?? null,
      );
      setUpdateRestarting(true);
    } catch (err) {
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      setInstallingUpdate(false);
    }
  };

  const openCleanupDialog = async () => {
    setCleanupOpen(true);
    setCleanupLoading(true);
    setCleanupError(null);
    setConfirmingDelete(false);
    setSelectedCleanupIds([]);
    try {
      const items = await getStorageUsage();
      setStorageItems(items);
    } catch (err) {
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      setCleanupLoading(false);
    }
  };

  const toggleCleanupItem = (id: string) => {
    setConfirmingDelete(false);
    setSelectedCleanupIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const selectUnusedCleanupItems = () => {
    setConfirmingDelete(false);
    setSelectedCleanupIds(
      storageItems.filter((item) => !item.active).map((item) => item.id),
    );
  };

  const performCleanupDelete = async () => {
    if (selectedCleanupIds.length === 0) return;
    setDeletingStorage(true);
    setCleanupError(null);
    try {
      if (onDeleteStorageItems) {
        await onDeleteStorageItems(selectedCleanupIds);
      } else {
        await deleteStorageItems(selectedCleanupIds);
      }
      setCleanupOpen(false);
      setConfirmingDelete(false);
      setSelectedCleanupIds([]);
    } catch (err) {
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      setDeletingStorage(false);
    }
  };

  const lang = draft.ui_language;
  const s = getStrings(lang).settings;
  const languages = [
    { code: "auto", label: s.autoDetect },
    { code: "ru", label: "Русский" },
    { code: "en", label: "English" },
    { code: "uk", label: "Українська" },
    { code: "de", label: "Deutsch" },
    { code: "es", label: "Español" },
    { code: "fr", label: "Français" },
  ];

  const download = view.engine.download_progress;
  const downloadPercent =
    download && download.total_bytes > 0
      ? Math.min(
          100,
          Math.round((download.received_bytes / download.total_bytes) * 100),
        )
      : 0;

  const parseExcludedTokens = (raw: string): string[] =>
    raw
      .split(/[\n,;]+/)
      .map((item) => item.trim())
      .filter((item) => item.length > 0);

  const mergeExcludedApps = (current: readonly string[], additions: readonly string[]) => {
    const next = [...current];
    const seen = new Set(next.map((a) => a.toLowerCase()));
    for (const item of additions) {
      const lower = item.toLowerCase();
      if (!seen.has(lower)) {
        seen.add(lower);
        next.push(item);
      }
    }
    return next;
  };

  const addExcludedApps = (raw: string) => {
    const tokens = parseExcludedTokens(raw);
    if (tokens.length > 0) {
      setExcludedApps((prev) => mergeExcludedApps(prev, tokens));
    }
    setExcludedAppInput("");
  };

  const removeExcludedApp = (appName: string) => {
    setExcludedApps((prev) => prev.filter((item) => item !== appName));
  };

  const saveAndClose = async () => {
    const custom_vocabulary = vocabText
      .split(/[\n,;]+/)
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
    const pendingExcluded = parseExcludedTokens(excludedAppInput);
    const excluded_apps = mergeExcludedApps(excludedApps, pendingExcluded);
    const currentEngine: AsrEngine = draft.asr_engine ?? "whisper";
    const finalAi: AiSettings = {
      ...draft.ai,
      profiles: withSnapshottedProfile(draft.ai, aiCheck?.models),
      recent_models:
        draft.ai.provider !== "disabled"
          ? recordRecentModel(draft.ai.recent_models, draft.ai.model)
          : (draft.ai.recent_models ?? []),
    };
    const finalScreen: ScreenCaptureSettings = {
      ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
      ...(draft.screen_capture ?? {}),
      excluded_apps,
    };
    const autoCheckUpdates = draft.auto_check_updates ?? true;
    const autoInstallUpdates = autoCheckUpdates
      ? (draft.auto_install_updates ?? false)
      : false;
    try {
      const ok = await onSaveSettings({
        ...draft,
        auto_check_updates: autoCheckUpdates,
        auto_install_updates: autoInstallUpdates,
        engine_models: {
          ...(draft.engine_models ?? {}),
          [currentEngine]: draft.model_id,
        },
        ai: finalAi,
        screen_capture: finalScreen,
        custom_binary_path: draft.custom_binary_path?.trim() || null,
        custom_sherpa_path: draft.custom_sherpa_path?.trim() || null,
        custom_vocabulary,
      });
      if (ok !== false) {
        onClose();
      }
    } catch {
      // Leave modal open if saving settings fails.
    }
  };

  useEffect(() => {
    const prevFocused =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const container = dialogRef.current;
    if (container && !container.contains(prevFocused)) {
      const firstFocusable = container.querySelector<HTMLElement>(
        'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
      );
      firstFocusable?.focus();
    }
    return () => {
      prevFocused?.focus?.();
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        if (cleanupOpen) {
          if (!deletingStorage) {
            setCleanupOpen(false);
            setConfirmingDelete(false);
          }
          return;
        }
        onClose();
        return;
      }
      if (event.key === "Tab" && !cleanupOpen && dialogRef.current) {
        const focusables = Array.from(
          dialogRef.current.querySelectorAll<HTMLElement>(
            'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
          ),
        ).filter((el) => el.offsetParent !== null);
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, cleanupOpen, deletingStorage]);

  const backendOptions: Array<{ value: BackendMode; label: string }> =
    view.engine.platform === "macos"
      ? [
          { value: "auto", label: s.backendAutoMac },
          { value: "metal", label: s.backendMetal },
          { value: "cpu", label: s.backendCpu },
        ]
      : [
          { value: "auto", label: s.backendAutoOther },
          { value: "cuda", label: s.backendCuda },
          { value: "cpu", label: s.backendCpu },
        ];

  const activeEngine: AsrEngine = draft.asr_engine ?? "whisper";
  const isGigaAm = activeEngine === "giga_am";
  const activeEngineReady = isGigaAm
    ? view.engine.sherpa_found
    : view.engine.whisper_found;
  const activeEnginePath = isGigaAm
    ? view.engine.sherpa_path
    : view.engine.whisper_path;
  const visibleModels = modelsForEngine(activeEngine);

  const activeAiPresets =
    draft.ai.provider === "disabled" ? [] : AI_PRESETS[draft.ai.provider];
  const matchedPreset = activeAiPresets.find(
    (p) =>
      p.base_url.replace(/\/+$/, "") === draft.ai.base_url.replace(/\/+$/, ""),
  );

  const activeProfileKey = aiProfileKey(draft.ai.provider, draft.ai.base_url);
  const activeProfileCachedModels =
    draft.ai.profiles?.[activeProfileKey]?.cached_models ?? [];

  const aiModelChoices = useMemo(() => {
    const unique = new Set<string>();
    const list: Array<{ value: string; label: string }> = [];
    const availablePool = new Set<string>([
      ...(aiCheck?.models ?? []),
      ...activeProfileCachedModels,
      ...(matchedPreset?.recommendedModels ?? []),
    ]);
    const addModel = (id: string, badge?: string) => {
      const trimmed = id.trim();
      if (!trimmed || unique.has(trimmed)) return;
      unique.add(trimmed);
      list.push({
        value: trimmed,
        label: badge ? `${trimmed} · ${badge}` : trimmed,
      });
    };

    for (const id of draft.ai.recent_models ?? []) {
      if (availablePool.size === 0 || availablePool.has(id)) {
        addModel(id, s.aiRecentPrefix);
      }
    }
    for (const id of aiCheck?.models ?? []) {
      addModel(id);
    }
    for (const id of activeProfileCachedModels) {
      addModel(id);
    }
    for (const id of matchedPreset?.recommendedModels ?? []) {
      addModel(id);
    }
    if (!customAiModelMode && draft.ai.model.trim()) {
      addModel(draft.ai.model);
    }
    list.push({ value: CUSTOM_AI_MODEL_VALUE, label: s.aiModelCustomOption });
    return list;
  }, [
    aiCheck?.models,
    activeProfileCachedModels,
    matchedPreset?.recommendedModels,
    draft.ai.recent_models,
    customAiModelMode,
    draft.ai.model,
    s.aiModelCustomOption,
    s.aiRecentPrefix,
  ]);

  const selectedCleanupBytes = storageItems
    .filter((item) => selectedCleanupIds.includes(item.id))
    .reduce((sum, item) => sum + item.bytes, 0);

  const navItems: Array<{
    id: SettingsCategory;
    label: string;
    icon: JSX.Element;
    alert?: boolean;
  }> = [
    { id: "speech", label: s.categories.speech, icon: <IconMic /> },
    { id: "screen", label: s.categories.screen, icon: <IconMonitor /> },
    { id: "ai", label: s.categories.ai, icon: <IconSparkles /> },
    { id: "shortcuts", label: s.categories.shortcuts, icon: <IconKeyboard /> },
    { id: "general", label: s.categories.general, icon: <IconSliders /> },
    {
      id: "system",
      label: s.categories.system,
      icon: <IconShield />,
      alert:
        view.engine.preflight_issues.length > 0 ||
        Boolean(updateInfo?.update_available),
    },
  ];

  const currentVersion = updateInfo?.current_version ?? "0.4.1";

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={s.dialogLabel}
      onClick={(e) => {
        if (e.target === e.currentTarget && !cleanupOpen) onClose();
      }}
    >
      <div className="modal-card modal-card--settings" ref={dialogRef}>
        <header className="modal-header">
          <h2>{s.title}</h2>
          <button
            type="button"
            className="modal-close-btn"
            aria-label={s.closeLabel}
            title={s.closeTitle}
            onClick={onClose}
          >
            <IconClose />
          </button>
        </header>

        {download && (
          <div className="download-banner download-banner--pinned">
            <div className="download-banner__head">
              <strong>{s.downloading(download.item)}</strong>
              <span className="download-banner__meta">
                <span>
                  {formatStorageSize(download.received_bytes, lang)}
                  {download.total_bytes > 0
                    ? ` / ${formatStorageSize(download.total_bytes, lang)} (${downloadPercent}%)`
                    : ""}
                </span>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={onCancelDownload}
                >
                  {s.cancelDownload}
                </button>
              </span>
            </div>
            <div className="processing-progress">
              <div
                className="processing-progress__fill"
                style={{ width: `${downloadPercent}%` }}
              />
            </div>
          </div>
        )}

        <div className="settings-layout">
          <nav className="settings-nav" role="tablist" aria-label={s.navLabel}>
            {navItems.map((item) => (
              <button
                key={item.id}
                type="button"
                role="tab"
                aria-selected={category === item.id}
                className={`settings-nav__item${category === item.id ? " is-active" : ""}`}
                onClick={() => setCategory(item.id)}
              >
                <span className="settings-nav__icon" aria-hidden="true">
                  {item.icon}
                </span>
                <span className="settings-nav__label">{item.label}</span>
                {item.alert && (
                  <span className="settings-nav__dot" aria-hidden="true" />
                )}
              </button>
            ))}
          </nav>

          <div className="settings-content" role="tabpanel">
            {category === "speech" && (
              <>
                <section className="settings-card">
                  <h3>{s.asrEngineLabel}</h3>
                  <div className="settings-row">
                    {(["whisper", "giga_am"] as AsrEngine[]).map((engineId) => (
                      <button
                        key={engineId}
                        type="button"
                        className={`btn btn--compact ai-preset-btn ${
                          activeEngine === engineId
                            ? "btn--primary"
                            : "btn--ghost"
                        }`}
                        onClick={() => selectAsrEngine(engineId)}
                      >
                        <span className="ai-preset-btn__icon" aria-hidden="true">
                          {engineId === "giga_am" ? <IconSber /> : <IconOpenAi />}
                        </span>
                        <span>{s.asrEngines[engineId]}</span>
                      </button>
                    ))}
                  </div>
                  <p className="settings-note">
                    {s.asrEngineHints[activeEngine]}
                  </p>
                </section>

                <section className="settings-card">
                  <div className="settings-card__head">
                    <h3>{isGigaAm ? s.gigaAmHeading : s.engineHeading}</h3>
                    <span
                      className={`engine-status-badge ${
                        activeEngineReady ? "is-ready" : "is-missing"
                      }`}
                    >
                      <span className="status-dot" aria-hidden="true" />
                      <span>
                        {activeEngineReady
                          ? s.engineStatusReady
                          : s.engineStatusMissing}
                      </span>
                    </span>
                  </div>

                  {activeEngineReady && activeEnginePath ? (
                    <div className="settings-path-row">
                      <span>{s.engineBinaryLabel}</span>
                      <code>{activeEnginePath}</code>
                    </div>
                  ) : (
                    <p className="settings-note">
                      {isGigaAm ? s.gigaAmMissingHint : s.engineMissingHint}
                    </p>
                  )}

                  {!isGigaAm && view.engine.can_auto_download_engine && (
                    <div className="settings-row">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={() => onDownloadEngine("cpu")}
                      >
                        {s.downloadCpu}
                      </button>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={() => onDownloadEngine("cuda")}
                      >
                        {s.downloadCuda}
                      </button>
                    </div>
                  )}

                  {isGigaAm &&
                    !view.engine.sherpa_found &&
                    view.engine.can_auto_download_sherpa && (
                      <div className="settings-row">
                        <button
                          type="button"
                          className="btn btn--primary btn--compact"
                          disabled={pendingDownload || download !== null}
                          onClick={onDownloadSherpaEngine}
                        >
                          <span>
                            {download &&
                            download.item.toLowerCase().includes("sherpa")
                              ? `${s.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                              : s.downloadSherpa(
                                  sherpaEstimatedSizeMb(view.engine.platform),
                                )}
                          </span>
                        </button>
                      </div>
                    )}

                  <label className="settings-field">
                    <span>
                      {isGigaAm ? s.customSherpaPathLabel : s.customPathLabel}
                    </span>
                    <input
                      type="text"
                      placeholder={s.customPathPlaceholderAuto}
                      value={
                        isGigaAm
                          ? (draft.custom_sherpa_path ?? "")
                          : (draft.custom_binary_path ?? "")
                      }
                      onChange={(e) =>
                        setDraft(
                          isGigaAm
                            ? { ...draft, custom_sherpa_path: e.target.value }
                            : { ...draft, custom_binary_path: e.target.value },
                        )
                      }
                    />
                  </label>
                </section>

                <section className="settings-card">
                  <div className="settings-card__head">
                    <h3>{s.modelHeading}</h3>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() => void openCleanupDialog()}
                    >
                      <IconTrash />
                      <span>{s.cleanupOpenBtn}</span>
                    </button>
                  </div>
                  <div className="model-grid">
                    {visibleModels.map((m) => {
                      const installed = view.engine.installed_models.includes(
                        m.id,
                      );
                      const selected = draft.model_id === m.id;
                      const isDownloadingThis =
                        download !== null && download.item === m.name;
                      return (
                        <div
                          key={m.id}
                          className={`model-card ${selected ? "is-selected" : ""}`}
                        >
                          <div className="model-card__info">
                            <strong className="model-card__title">
                              <span>{m.name}</span>
                              <span className="model-size-badge">
                                {m.sizeMb} {s.modelMb}
                              </span>
                              {m.badge && (
                                <span className="model-tag">{m.badge}</span>
                              )}
                            </strong>
                            <span className="model-card__desc">
                              {s.modelSummary[m.id]}
                            </span>
                          </div>
                          <div className="model-card__actions">
                            {installed ? (
                              selected ? (
                                <span className="model-active-badge">
                                  <IconCheck />
                                  <span>{s.activeBadge}</span>
                                </span>
                              ) : (
                                <button
                                  type="button"
                                  className="btn btn--ghost btn--compact"
                                  onClick={() =>
                                    setDraft({
                                      ...draft,
                                      model_id: m.id,
                                      engine_models: {
                                        ...(draft.engine_models ?? {}),
                                        [activeEngine]: m.id,
                                      },
                                    })
                                  }
                                >
                                  {s.selectBtn}
                                </button>
                              )
                            ) : (
                              <button
                                type="button"
                                className="btn btn--primary btn--compact"
                                disabled={pendingDownload || download !== null}
                                onClick={() => onDownloadModel(m.id)}
                              >
                                {isDownloadingThis
                                  ? `${s.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                                  : s.downloadBtn}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </section>

                <section className="settings-card">
                  <h3>{s.paramsHeading}</h3>
                  <div className="settings-grid-2">
                    <div className="settings-field">
                      <span>{s.modeLabel}</span>
                      <SelectMenu
                        ariaLabel={s.modeLabel}
                        value={draft.transcription_mode}
                        options={[
                          { value: "live", label: s.modeLive },
                          { value: "post_call", label: s.modePostCall },
                        ]}
                        onChange={(value) =>
                          setDraft({
                            ...draft,
                            transcription_mode: value as TranscriptionMode,
                          })
                        }
                      />
                    </div>

                    {isGigaAm ? (
                      <div className="settings-field">
                        <span>{s.languageLabel}</span>
                        <div className="settings-readonly-pill">
                          {s.gigaAmLanguageNote}
                        </div>
                      </div>
                    ) : (
                      <>
                        <div className="settings-field">
                          <span>{s.languageLabel}</span>
                          <SelectMenu
                            ariaLabel={s.languageLabel}
                            value={draft.language}
                            options={languages.map((l) => ({
                              value: l.code,
                              label: l.label,
                            }))}
                            onChange={(value) =>
                              setDraft({ ...draft, language: value })
                            }
                          />
                        </div>

                        <div className="settings-field">
                          <span>{s.backendLabel}</span>
                          <SelectMenu
                            ariaLabel={s.backendLabel}
                            value={draft.backend}
                            options={backendOptions}
                            onChange={(value) =>
                              setDraft({
                                ...draft,
                                backend: value as BackendMode,
                              })
                            }
                          />
                        </div>
                      </>
                    )}
                  </div>

                  <label className="settings-field">
                    <span>{s.vocabLabel}</span>
                    <input
                      type="text"
                      placeholder="Kubernetes, PostgreSQL, Tauri, TypeScript"
                      value={vocabText}
                      onChange={(e) => setVocabText(e.target.value)}
                    />
                  </label>
                </section>
              </>
            )}

            {category === "ai" && (
              <>
                <section className="settings-card">
                  <h3>{s.aiHeading}</h3>
                <div className="settings-field">
                  <span>{s.aiProviderLabel}</span>
                  <div className="settings-row">
                    {(["disabled", "local", "cloud"] as AiProvider[]).map(
                      (provider) => (
                        <button
                          key={provider}
                          type="button"
                          className={`btn btn--compact ${
                            draft.ai.provider === provider
                              ? "btn--primary"
                              : "btn--ghost"
                          }`}
                          onClick={() => selectAiProvider(provider)}
                        >
                          <span>{s.aiProviders[provider]}</span>
                        </button>
                      ),
                    )}
                  </div>
                </div>

                {draft.ai.provider !== "disabled" && (
                  <>
                    <div className="settings-field">
                      <span>{s.aiPresetsLabel}</span>
                      <div className="settings-row">
                        {AI_PRESETS[draft.ai.provider].map((preset) => {
                          const normalizedPresetUrl = preset.base_url
                            .replace(/\/+$/, "")
                            .toLowerCase();
                          const active =
                            draft.ai.base_url.replace(/\/+$/, "").toLowerCase() ===
                            normalizedPresetUrl;
                          const isLive =
                            draft.ai.provider === "local" &&
                            localProbes.some(
                              (p) =>
                                p.available &&
                                p.base_url.replace(/\/+$/, "").toLowerCase() ===
                                  normalizedPresetUrl,
                            );
                          return (
                            <button
                              key={preset.label}
                              type="button"
                              className={`btn btn--compact ai-preset-btn ${
                                active ? "btn--primary" : "btn--ghost"
                              }`}
                              title={isLive ? s.localDetectedBadge : undefined}
                              onClick={() => {
                                if (active) return;
                                setCustomAiModelMode(false);
                                setAutoPickedModel(null);
                                aiTestSeqRef.current += 1;
                                setTestingAi(false);
                                setAiCheck(null);
                                setDraft((prev) => {
                                  const profiles = withSnapshottedProfile(prev.ai);
                                  const nextKey = aiProfileKey(
                                    prev.ai.provider,
                                    preset.base_url,
                                  );
                                  const restored = profiles[nextKey];
                                  return {
                                    ...prev,
                                    ai: {
                                      ...prev.ai,
                                      base_url:
                                        restored?.base_url || preset.base_url,
                                      model: restored?.model || preset.model,
                                      api_key: restored?.api_key ?? "",
                                      profiles,
                                    },
                                  };
                                });
                              }}
                            >
                              {preset.icon && (
                                <span
                                  className="ai-preset-btn__icon"
                                  aria-hidden="true"
                                >
                                  {preset.icon}
                                </span>
                              )}
                              <span>{preset.label}</span>
                              {isLive && (
                                <span
                                  className="ai-preset-btn__live-dot"
                                  aria-label={s.localDetectedBadge}
                                />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    <div className="settings-ai-grid">
                      <label className="settings-field">
                        <span>{s.aiBaseUrlLabel}</span>
                        <input
                          type="url"
                          value={draft.ai.base_url}
                          onChange={(e) =>
                            updateAi({ base_url: e.target.value })
                          }
                        />
                      </label>

                      <div className="settings-field">
                        <span>{s.aiModelLabel}</span>
                        <div className="ai-model-row">
                          <SelectMenu
                            ariaLabel={s.aiModelLabel}
                            searchable
                            searchPlaceholder={s.aiModelSearchPlaceholder}
                            value={
                              customAiModelMode
                                ? CUSTOM_AI_MODEL_VALUE
                                : draft.ai.model
                            }
                            options={aiModelChoices}
                            onChange={(val) => {
                              if (val === CUSTOM_AI_MODEL_VALUE) {
                                setCustomAiModelMode(true);
                                return;
                              }
                              setCustomAiModelMode(false);
                              updateAi({ model: val });
                            }}
                          />
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact ai-model-refresh"
                            aria-label={s.aiFetchModelsTitle}
                            title={s.aiFetchModelsTitle}
                            disabled={testingAi}
                            onClick={() => void runAiTest()}
                          >
                            <IconRefresh />
                          </button>
                        </div>
                      </div>
                    </div>

                    {customAiModelMode && (
                      <label className="settings-field">
                        <span>{s.aiModelCustomLabel}</span>
                        <input
                          type="text"
                          value={draft.ai.model}
                          onChange={(e) => updateAi({ model: e.target.value })}
                        />
                      </label>
                    )}

                    {autoPickedModel && (
                      <p className="settings-hint-inline">
                        {s.aiAutoPickedNotice(autoPickedModel)}
                      </p>
                    )}

                    {draft.ai.provider === "cloud" ||
                    showLocalApiKey ||
                    draft.ai.api_key.trim() !== "" ? (
                      <label className="settings-field">
                        <span>{s.aiApiKeyLabel}</span>
                        <input
                          type="password"
                          placeholder={s.aiApiKeyPlaceholder}
                          value={draft.ai.api_key}
                          onChange={(e) => updateAi({ api_key: e.target.value })}
                        />
                      </label>
                    ) : (
                      <div className="settings-api-toggle">
                        <button
                          type="button"
                          className="btn-link"
                          onClick={() => setShowLocalApiKey(true)}
                        >
                          {s.aiApiKeyOptionalToggle}
                        </button>
                      </div>
                    )}

                    <div className="settings-field">
                      <span>{s.aiPresetLabel}</span>
                      <SelectMenu
                        ariaLabel={s.aiPresetLabel}
                        value={draft.ai.analysis_preset ?? "auto"}
                        options={ANALYSIS_PRESET_ORDER.map((preset) => ({
                          value: preset,
                          label: s.aiPresets[preset],
                        }))}
                        onChange={(val) =>
                          updateAi({
                            analysis_preset: val as AnalysisPreset,
                          })
                        }
                      />
                    </div>

                    <div className="settings-ai-footer">
                      <div className="settings-toggle-list">
                        <label className="settings-toggle">
                          <span>
                            <strong>{s.aiAutoAnalyzeLabel}</strong>
                            <small>{s.aiAutoAnalyzeHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={draft.ai.auto_analyze}
                            onChange={(e) =>
                              updateAi({ auto_analyze: e.target.checked })
                            }
                          />
                        </label>

                        <label className="settings-toggle">
                          <span>
                            <strong>{s.aiAutoTitleLabel}</strong>
                            <small>{s.aiAutoTitleHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={draft.ai.auto_title ?? false}
                            onChange={(e) =>
                              updateAi({ auto_title: e.target.checked })
                            }
                          />
                        </label>
                      </div>

                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={testingAi}
                        onClick={() => void runAiTest()}
                      >
                        <span>{testingAi ? s.aiTesting : s.aiTestBtn}</span>
                      </button>
                    </div>

                    {aiCheck !== null && (
                      <p
                        className={`settings-ai-status ${aiCheck.ok ? "is-ok" : "is-error"}`}
                      >
                        {aiCheck.message}
                      </p>
                    )}
                  </>
                )}
                </section>

                {draft.ai.provider === "local" &&
                  llamaStatus &&
                  (matchedPreset?.label === "llama-server" ||
                    llamaStatus.running) && (
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <div>
                        <h3>{s.llamaHeading}</h3>
                        {llamaStatus.server_path && (
                          <p className="settings-note">
                            {s.llamaBinaryLabel}: <code>{llamaStatus.server_path}</code>
                          </p>
                        )}
                      </div>
                      <span
                        className={`llama-status-pill ${
                          llamaStatus.running
                            ? "is-running"
                            : llamaStatus.server_found
                              ? "is-ready"
                              : "is-missing"
                        }`}
                      >
                        {llamaStatus.running
                          ? s.llamaStatusRunning
                          : llamaStatus.server_found
                            ? s.llamaStatusReady
                            : s.llamaStatusMissing}
                      </span>
                    </div>

                    {!llamaStatus.server_found && (
                      <p className="settings-note">{s.llamaMissingHint}</p>
                    )}

                    <div className="settings-ai-grid">
                      {llamaStatus.installed_models.length > 0 && (
                        <div className="settings-field">
                          <span>{s.llamaActiveModelLabel}</span>
                          <SelectMenu
                            ariaLabel={s.llamaActiveModelLabel}
                            value={effectiveGgufPath}
                            options={[
                              {
                                value: "",
                                label: s.llamaSelectModelPlaceholder,
                              },
                              ...llamaStatus.installed_models.map((m) => ({
                                value: m.path,
                                label: `${m.name} (${formatStorageSize(m.size_bytes, lang)})`,
                              })),
                            ]}
                            onChange={(val) =>
                              updateAi({
                                managed_gguf_path: val || null,
                              })
                            }
                          />
                        </div>
                      )}

                      <label className="settings-field">
                        <span>{s.llamaCustomGgufLabel}</span>
                        <input
                          type="text"
                          placeholder={s.llamaCustomGgufPlaceholder}
                          value={draft.ai.managed_gguf_path ?? ""}
                          onChange={(e) =>
                            updateAi({
                              managed_gguf_path: e.target.value.trim()
                                ? e.target.value
                                : null,
                            })
                          }
                        />
                      </label>
                    </div>

                    <div className="settings-row">
                      {llamaStatus.running ? (
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          onClick={() => onStopLlamaServer?.()}
                        >
                          <span>{s.llamaStopBtn}</span>
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="btn btn--primary btn--compact"
                          disabled={
                            !llamaStatus.server_found ||
                            !effectiveGgufPath ||
                            startingLlama
                          }
                          onClick={() => void handleStartLlama()}
                        >
                          <span>{s.llamaStartBtn}</span>
                        </button>
                      )}
                    </div>

                    {llamaStatus.last_error && (
                      <p className="settings-ai-status is-error">
                        {llamaStatus.last_error}
                      </p>
                    )}

                    {llamaStatus.catalog.length > 0 && (
                      <div className="settings-field">
                        <span>{s.llamaCatalogHeading}</span>
                        <div className="llama-catalog">
                          {llamaStatus.catalog.map((item) => {
                            const isInstalled =
                              llamaStatus.installed_models.some(
                                (m) =>
                                  m.path.endsWith(`/${item.filename}`) ||
                                  m.path.endsWith(`\\${item.filename}`) ||
                                  m.name === item.filename,
                              );
                            return (
                              <div key={item.id} className="llama-catalog-row">
                                <div className="llama-catalog-row__info">
                                  <strong>{item.name}</strong>
                                  <small>{item.summary}</small>
                                </div>
                                {isInstalled ? (
                                  <span className="model-active-badge">
                                    {s.llamaDownloadedTag}
                                  </span>
                                ) : (
                                  <button
                                    type="button"
                                    className="btn btn--ghost btn--compact"
                                    disabled={pendingDownload || download !== null}
                                    onClick={() =>
                                      onDownloadLlamaModel?.(item.id)
                                    }
                                  >
                                    <span>{s.llamaDownloadBtn(item.size_mb)}</span>
                                  </button>
                                )}
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    )}
                  </section>
                )}
              </>
            )}

            {category === "screen" && (
              <>
                <section className="settings-card">
                  <h3>{s.screenHeading}</h3>
                  <p className="settings-note">{s.screenDesc}</p>

                  <div className="settings-field">
                    <span>{s.screenModeLabel}</span>
                    <div className="settings-row">
                      {(["off", "manual", "auto"] as ScreenCaptureMode[]).map((mode) => (
                        <button
                          key={mode}
                          type="button"
                          className={`btn btn--compact ${
                            (draft.screen_capture?.mode ?? "off") === mode
                              ? "btn--primary"
                              : "btn--ghost"
                          }`}
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                ...(prev.screen_capture ?? {}),
                                mode,
                              },
                            }))
                          }
                        >
                          <span>{s.screenModes[mode]}</span>
                        </button>
                      ))}
                    </div>
                  </div>

                  {(draft.screen_capture?.mode ?? "off") !== "off" && (
                    <>
                      <div className="settings-grid-2">
                        <div className="settings-field">
                          <span>{s.screenScopeLabel}</span>
                          <div className="settings-row">
                            {(["active_window", "display"] as CaptureScope[]).map(
                              (scope) => (
                                <button
                                  key={scope}
                                  type="button"
                                  className={`btn btn--compact ${
                                    (draft.screen_capture?.scope ?? "active_window") ===
                                    scope
                                      ? "btn--primary"
                                      : "btn--ghost"
                                  }`}
                                  onClick={() =>
                                    setDraft((prev) => ({
                                      ...prev,
                                      screen_capture: {
                                        ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                        ...(prev.screen_capture ?? {}),
                                        scope,
                                      },
                                    }))
                                  }
                                >
                                  <span>{s.screenScopes[scope]}</span>
                                </button>
                              ),
                            )}
                          </div>
                        </div>

                        <div className="settings-field">
                          <span>{s.screenResLabel}</span>
                          <div className="settings-row">
                            {[1920, 2560].map((dim) => (
                              <button
                                key={dim}
                                type="button"
                                className={`btn btn--compact ${
                                  (draft.screen_capture?.max_dimension ?? 1920) === dim
                                    ? "btn--primary"
                                    : "btn--ghost"
                                }`}
                                onClick={() =>
                                  setDraft((prev) => ({
                                    ...prev,
                                    screen_capture: {
                                      ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                      ...(prev.screen_capture ?? {}),
                                      max_dimension: dim,
                                    },
                                  }))
                                }
                              >
                                <span>{dim === 1920 ? "1080p" : "1440p"}</span>
                              </button>
                            ))}
                          </div>
                        </div>
                      </div>

                      <div className="settings-toggle-list">
                        <label className="settings-toggle">
                          <span>
                            <strong>{s.screenOcrLabel}</strong>
                            <small>{s.screenOcrHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={draft.screen_capture?.ocr_enabled ?? true}
                            onChange={(e) =>
                              setDraft((prev) => ({
                                ...prev,
                                screen_capture: {
                                  ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                  ...(prev.screen_capture ?? {}),
                                  ocr_enabled: e.target.checked,
                                },
                              }))
                            }
                          />
                        </label>

                        <label className="settings-toggle">
                          <span>
                            <strong>{s.screenAutoLinkAiLabel}</strong>
                            <small>{s.screenAutoLinkAiHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={draft.screen_capture?.auto_link_ai ?? true}
                            onChange={(e) =>
                              setDraft((prev) => ({
                                ...prev,
                                screen_capture: {
                                  ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                  ...(prev.screen_capture ?? {}),
                                  auto_link_ai: e.target.checked,
                                },
                              }))
                            }
                          />
                        </label>
                      </div>
                    </>
                  )}
                </section>

                {(draft.screen_capture?.mode ?? "off") !== "off" && (
                  <section className="settings-card">
                    <h3>{s.screenPrivacyHeading}</h3>

                    <div className="settings-field">
                      <span>{s.screenExcludedLabel}</span>
                      <div className="excluded-apps-editor">
                        {excludedApps.map((appName) => (
                          <span key={appName} className="excluded-app-chip">
                            <span>{appName}</span>
                            <button
                              type="button"
                              className="excluded-app-chip__remove"
                              aria-label={s.screenExcludedRemove(appName)}
                              onClick={() => removeExcludedApp(appName)}
                            >
                              ×
                            </button>
                          </span>
                        ))}
                        <input
                          type="text"
                          className="excluded-apps-editor__input"
                          aria-label={s.screenExcludedLabel}
                          placeholder={s.screenExcludedPlaceholder}
                          value={excludedAppInput}
                          onChange={(e) => setExcludedAppInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" || e.key === ",") {
                              e.preventDefault();
                              addExcludedApps(excludedAppInput);
                            } else if (
                              e.key === "Backspace" &&
                              excludedAppInput === "" &&
                              excludedApps.length > 0
                            ) {
                              setExcludedApps((prev) => prev.slice(0, -1));
                            }
                          }}
                          onBlur={() => {
                            if (excludedAppInput.trim()) {
                              addExcludedApps(excludedAppInput);
                            }
                          }}
                        />
                      </div>
                      <small className="settings-note">{s.screenExcludedHint}</small>
                    </div>

                    <div className="settings-grid-2">
                      <label className="settings-field">
                        <span>{s.screenDiskBudgetLabel}</span>
                        <input
                          type="number"
                          min={50}
                          max={10000}
                          value={draft.screen_capture?.disk_budget_mb ?? 500}
                          onChange={(e) =>
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                ...(prev.screen_capture ?? {}),
                                disk_budget_mb: Math.max(50, Number(e.target.value) || 500),
                              },
                            }))
                          }
                        />
                      </label>
                      <label className="settings-field">
                        <span>{s.screenRetentionLabel}</span>
                        <input
                          type="number"
                          min={1}
                          max={365}
                          value={draft.screen_capture?.filmstrip_retention_days ?? 14}
                          onChange={(e) =>
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
                                ...(prev.screen_capture ?? {}),
                                filmstrip_retention_days: Math.max(
                                  1,
                                  Number(e.target.value) || 14,
                                ),
                              },
                            }))
                          }
                        />
                      </label>
                    </div>

                  </section>
                )}
              </>
            )}

            {category === "shortcuts" && (() => {
              const isMac = view.engine.platform === "macos";
              const mod = isMac ? "⌘" : "Ctrl";
              const shift = isMac ? "⇧" : "Shift";
              const screenOff = (draft.screen_capture?.mode ?? "off") === "off";
              const globalEnabled = draft.global_shortcut_enabled ?? true;
              const globalRows: Array<{
                label: string;
                keys: readonly string[];
                requiresScreen?: boolean;
              }> = [
                { label: s.shortcutActions.recordToggle, keys: [mod, shift, "0"] },
                {
                  label: s.shortcutActions.quickSnap,
                  keys: [mod, shift, "9"],
                  requiresScreen: true,
                },
                {
                  label: s.shortcutActions.quickAnnotate,
                  keys: [mod, shift, "8"],
                  requiresScreen: true,
                },
                {
                  label: s.shortcutActions.pauseScreen,
                  keys: [mod, shift, "7"],
                  requiresScreen: true,
                },
              ];
              const appRows: Array<{ label: string; keys: readonly string[] }> = [
                { label: s.shortcutActions.searchCalls, keys: [mod, "K"] },
                { label: s.shortcutActions.searchTranscript, keys: [mod, "F"] },
                { label: s.shortcutActions.copyTranscript, keys: [mod, shift, "C"] },
                { label: s.shortcutActions.openSettings, keys: [mod, ","] },
              ];
              const mediaRows: Array<{
                label: string;
                keys: readonly string[];
                pairKeys?: readonly string[];
              }> = [
                { label: s.shortcutActions.playPause, keys: ["Space"] },
                { label: s.shortcutActions.seekAudio, keys: ["←"], pairKeys: ["→"] },
                { label: s.shortcutActions.undoMarkup, keys: [mod, "Z"] },
                { label: s.shortcutActions.redoMarkup, keys: [mod, shift, "Z"] },
              ];

              return (
                <>
                  <section className="settings-card">
                    <h3>{s.shortcutsGlobalHeading}</h3>
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.globalShortcutLabel}</strong>
                        <small>{s.globalShortcutHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={globalEnabled}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            global_shortcut_enabled: e.target.checked,
                          })
                        }
                      />
                    </label>
                    <ul
                      className={`shortcut-list${globalEnabled ? "" : " is-muted"}`}
                    >
                      {globalRows.map((row) => (
                        <li key={row.label} className="shortcut-row">
                          <span className="shortcut-row__label">
                            <span>{row.label}</span>
                            {row.requiresScreen && screenOff && (
                              <button
                                type="button"
                                className="shortcut-row__tag"
                                onClick={() => setCategory("screen")}
                              >
                                {s.shortcutsScreenOffTag}
                              </button>
                            )}
                          </span>
                          <KeyCombo keys={row.keys} />
                        </li>
                      ))}
                    </ul>
                  </section>

                  <section className="settings-card">
                    <h3>{s.shortcutsAppHeading}</h3>
                    <ul className="shortcut-list">
                      {appRows.map((row) => (
                        <li key={row.label} className="shortcut-row">
                          <span className="shortcut-row__label">{row.label}</span>
                          <KeyCombo keys={row.keys} />
                        </li>
                      ))}
                    </ul>
                  </section>

                  <section className="settings-card">
                    <h3>{s.shortcutsMediaHeading}</h3>
                    <ul className="shortcut-list">
                      {mediaRows.map((row) => (
                        <li key={row.label} className="shortcut-row">
                          <span className="shortcut-row__label">{row.label}</span>
                          {row.pairKeys ? (
                            <span className="shortcut-pair">
                              <KeyCombo keys={row.keys} />
                              <span className="shortcut-pair__sep" aria-hidden="true">
                                /
                              </span>
                              <KeyCombo keys={row.pairKeys} />
                            </span>
                          ) : (
                            <KeyCombo keys={row.keys} />
                          )}
                        </li>
                      ))}
                    </ul>
                  </section>
                </>
              );
            })()}

            {category === "general" && (
              <>
                <section className="settings-card">
                  <h3>{s.generalHeading}</h3>
                  <div className="settings-field">
                    <span>{s.uiLanguageLabel}</span>
                    <div className="settings-row">
                      <button
                        type="button"
                        className={`btn btn--compact ${
                          draft.ui_language === "ru"
                            ? "btn--primary"
                            : "btn--ghost"
                        }`}
                        onClick={() =>
                          setDraft({ ...draft, ui_language: "ru" })
                        }
                      >
                        <span>Русский</span>
                      </button>
                      <button
                        type="button"
                        className={`btn btn--compact ${
                          draft.ui_language === "en"
                            ? "btn--primary"
                            : "btn--ghost"
                        }`}
                        onClick={() =>
                          setDraft({ ...draft, ui_language: "en" })
                        }
                      >
                        <span>English</span>
                      </button>
                    </div>
                  </div>
                </section>

                {onOpenOnboarding && (
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <div>
                        <h3>{s.setupWizardHeading}</h3>
                        <p className="settings-note">{s.setupWizardDesc}</p>
                      </div>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => {
                          onClose();
                          onOpenOnboarding();
                        }}
                      >
                        <span>{s.setupWizard}</span>
                      </button>
                    </div>
                  </section>
                )}
              </>
            )}

            {category === "system" && (
              <>
                <section className="settings-card">
                  <div className="settings-card__head">
                    <div>
                      <h3>{s.updatesHeading}</h3>
                      <p className="settings-note">{s.updatesDesc}</p>
                    </div>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      disabled={checkingUpdates}
                      onClick={() => void runUpdateCheck()}
                    >
                      <span>
                        {checkingUpdates ? s.checkingUpdates : s.checkUpdatesBtn}
                      </span>
                    </button>
                  </div>

                  <div className="settings-toggle-list">
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.autoCheckUpdatesLabel}</strong>
                        <small>{s.autoCheckUpdatesHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={draft.auto_check_updates ?? true}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            auto_check_updates: e.target.checked,
                            ...(e.target.checked ? {} : { auto_install_updates: false }),
                          }))
                        }
                      />
                    </label>

                    <label className="settings-toggle">
                      <span>
                        <strong>{s.autoInstallUpdatesLabel}</strong>
                        <small>{s.autoInstallUpdatesHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        disabled={!(draft.auto_check_updates ?? true)}
                        checked={
                          (draft.auto_check_updates ?? true) &&
                          (draft.auto_install_updates ?? false)
                        }
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            auto_install_updates: e.target.checked,
                          }))
                        }
                      />
                    </label>
                  </div>

                  {updateError !== null && (
                    <p className="settings-ai-status is-error">{updateError}</p>
                  )}

                  {updateInfo !== null && updateInfo.error && (
                    <p className="settings-ai-status is-error">
                      {updateInfo.error}
                    </p>
                  )}

                  {updateInfo !== null && !updateInfo.error && (
                    <div
                      className={`settings-ai-status ${
                        updateInfo.update_available ? "is-warn" : "is-ok"
                      }`}
                    >
                      <div className="settings-update-row">
                        <span>
                          {updateInfo.update_available &&
                          updateInfo.latest_version
                            ? s.updateAvailable(updateInfo.latest_version)
                            : s.upToDate(
                                updateInfo.latest_version ??
                                  updateInfo.current_version,
                              )}
                        </span>
                        <div className="settings-update-actions">
                          {updateInfo.update_available &&
                            updateInfo.can_auto_install &&
                            updateInfo.download_url &&
                            updateInfo.asset_name && (
                              <button
                                type="button"
                                className="btn btn--primary btn--compact"
                                disabled={
                                  installingUpdate ||
                                  updateRestarting ||
                                  updateBlockedBySession
                                }
                                onClick={() => void runInstallUpdate()}
                              >
                                <span>
                                  {updateRestarting
                                    ? s.restartingForUpdate
                                    : installingUpdate
                                      ? s.installingUpdate
                                      : s.installUpdateBtn}
                                </span>
                              </button>
                            )}
                          {updateInfo.release_url && (
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() =>
                                void Promise.resolve(
                                  openExternalUrl(updateInfo.release_url),
                                ).catch(() => {})
                              }
                            >
                              <span>{s.openReleaseBtn}</span>
                            </button>
                          )}
                        </div>
                      </div>
                      {updateInfo.update_available &&
                        updateInfo.can_auto_install &&
                        updateBlockedBySession && (
                          <p className="settings-note">{s.updateBusyHint}</p>
                        )}
                      {updateRestarting && (
                        <p className="settings-ai-status is-ok">
                          {s.restartingForUpdate}
                        </p>
                      )}
                    </div>
                  )}
                </section>

                <section className="settings-card">
                  <div className="settings-card__head">
                    <div>
                      <h3>{s.cleanupSystemHeading}</h3>
                      <p className="settings-note">{s.cleanupSystemDesc}</p>
                    </div>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() => void openCleanupDialog()}
                    >
                      <IconTrash />
                      <span>{s.cleanupSystemBtn}</span>
                    </button>
                  </div>
                </section>

                <section className="settings-card">
                  <div className="settings-card__head">
                    <div>
                      <h3>{s.envHeading}</h3>
                      <p className="settings-note">{s.envDesc}</p>
                    </div>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={onCheckPreflight}
                    >
                      <span>{s.checkEnv}</span>
                    </button>
                  </div>

                  {view.engine.preflight_issues.length === 0 ? (
                    <p className="settings-ai-status is-ok">{s.envAllGood}</p>
                  ) : (
                    view.engine.preflight_issues.map((issue) => (
                      <p
                        key={issue.id}
                        className={`settings-issue ${issue.fatal ? "is-fatal" : ""}`}
                      >
                        {issue.message}
                      </p>
                    ))
                  )}
                </section>

                <section className="settings-card">
                  <div className="settings-card__head">
                    <div>
                      <h3>{s.diagnosticsHeading}</h3>
                      <p className="settings-note">{s.diagnosticsDesc}</p>
                    </div>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      title={s.diagnosticsTitle}
                      onClick={onCopyDiagnostics}
                    >
                      <span>{s.diagnostics}</span>
                    </button>
                  </div>
                </section>
              </>
            )}
          </div>
        </div>

        <footer className="modal-footer modal-footer--split">
          <div className="modal-footer__meta">
            <span className="modal-version">
              {s.versionLabel(currentVersion)}
            </span>
            <span className="modal-footer__sep" aria-hidden="true">
              ·
            </span>
            <button
              type="button"
              className="modal-github-link"
              title={s.githubTitle}
              onClick={() =>
                void Promise.resolve(openExternalUrl(VOXI_GITHUB_URL)).catch(
                  () => {},
                )
              }
            >
              <IconGitHub />
              <span>GitHub</span>
            </button>
          </div>
          <div className="modal-footer__tools">
            <button
              type="button"
              className="btn btn--ghost"
              onClick={onClose}
            >
              <span>{s.cancel}</span>
            </button>
            <button
              type="button"
              className="btn btn--primary"
              onClick={() => void saveAndClose()}
            >
              <span>{s.save}</span>
            </button>
          </div>
        </footer>

        {cleanupOpen && (
          <div
            className="cleanup-overlay"
            role="dialog"
            aria-modal="true"
            aria-label={s.cleanupTitle}
            onClick={(e) => {
              if (e.target === e.currentTarget && !deletingStorage) {
                setCleanupOpen(false);
                setConfirmingDelete(false);
              }
            }}
          >
            <div className="cleanup-dialog">
              <header className="cleanup-dialog__head">
                <div>
                  <h3>{s.cleanupTitle}</h3>
                  <p className="settings-note">{s.cleanupDesc}</p>
                </div>
                <button
                  type="button"
                  className="modal-close-btn"
                  aria-label={s.closeLabel}
                  disabled={deletingStorage}
                  onClick={() => {
                    setCleanupOpen(false);
                    setConfirmingDelete(false);
                  }}
                >
                  <IconClose />
                </button>
              </header>

              <div className="cleanup-dialog__body">
                {cleanupLoading ? (
                  <p className="settings-note">{s.cleanupLoading}</p>
                ) : storageItems.length === 0 ? (
                  <p className="settings-note">{s.cleanupEmpty}</p>
                ) : (
                  <div className="cleanup-list">
                    {storageItems.map((item) => {
                      const checked = selectedCleanupIds.includes(item.id);
                      const kindLabel =
                        s.cleanupKinds[
                          item.kind as keyof typeof s.cleanupKinds
                        ] ?? item.kind;
                      return (
                        <label
                          key={item.id}
                          className={`cleanup-item${checked ? " is-checked" : ""}`}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={deletingStorage}
                            onChange={() => toggleCleanupItem(item.id)}
                          />
                          <div className="cleanup-item__info">
                            <strong>
                              {item.label}
                              {item.active && (
                                <span className="cleanup-badge">
                                  {s.cleanupActiveTag}
                                </span>
                              )}
                            </strong>
                            <span>{kindLabel}</span>
                          </div>
                          <span className="cleanup-item__size">
                            {formatStorageSize(item.bytes, lang)}
                          </span>
                        </label>
                      );
                    })}
                  </div>
                )}

                {cleanupError && (
                  <p className="settings-ai-status is-error">{cleanupError}</p>
                )}

                {confirmingDelete && (
                  <div className="cleanup-confirm" role="alert">
                    <p>
                      {s.cleanupConfirmTitle(
                        selectedCleanupIds.length,
                        formatStorageSize(selectedCleanupBytes, lang),
                      )}
                    </p>
                    <div className="cleanup-confirm__actions">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={deletingStorage}
                        onClick={() => setConfirmingDelete(false)}
                      >
                        {s.cleanupConfirmCancel}
                      </button>
                      <button
                        type="button"
                        className="btn btn--danger btn--compact"
                        disabled={deletingStorage}
                        onClick={() => void performCleanupDelete()}
                      >
                        {s.cleanupConfirmApply}
                      </button>
                    </div>
                  </div>
                )}
              </div>

              <footer className="cleanup-dialog__foot">
                {storageItems.some((i) => !i.active) ? (
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={cleanupLoading || deletingStorage}
                    onClick={selectUnusedCleanupItems}
                  >
                    {s.cleanupSelectUnused}
                  </button>
                ) : (
                  <span />
                )}
                {!confirmingDelete && (
                  <button
                    type="button"
                    className="btn btn--danger btn--compact"
                    disabled={
                      cleanupLoading ||
                      deletingStorage ||
                      selectedCleanupIds.length === 0
                    }
                    onClick={() => setConfirmingDelete(true)}
                  >
                    {s.cleanupDeleteBtn(
                      formatStorageSize(selectedCleanupBytes, lang),
                    )}
                  </button>
                )}
              </footer>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
