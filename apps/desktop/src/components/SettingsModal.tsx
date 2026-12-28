import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MutableRefObject,
} from "react";

import {
  checkUpdates,
  deleteStorageItems,
  getAiConfigPrompt,
  getMcpConfigSnippet,
  getStorageUsage,
  installUpdate,
  openExternalUrl,
  pickCustomGgufModel,
  pickExportFolder,
  pickTemplateMarkdown,
  probeLocalAiServers,
  proposeAiConfig,
  testAiConnection,
  unloadAsrModel,
} from "../api";
import {
  AI_PRESETS,
  aiProfileKey,
  findAiPreset,
  recordRecentModel,
  withSnapshottedProfile,
  type AiPreset,
} from "../aiProviders";
export { AI_PRESETS, aiProfileKey, findAiPreset, recordRecentModel, type AiPreset };
import { getStrings } from "../i18n";
import {
  APP_VERSION,
  ASR_MODELS,
  DEFAULT_EXCLUDED_APPS,
  DEFAULT_SHORTCUTS_SETTINGS,
  defaultAiTemplatesForLang,
  defaultModelForEngine,
  defaultScreenCaptureSettings,
  formatShortcutKeys,
  formatStorageSize,
  isActiveEngineFound,
  type AiConfigProposal,
  type AiConnectionCheck,
  type AiProjectRule,
  type AiProvider,
  type AiProviderProfile,
  type AiSettings,
  type AiTemplate,
  type AppSettings,
  type AsrEngine,
  type BackendMode,
  type CaptureScope,
  type DesktopViewState,
  type LocalAiProbe,
  type ModelId,
  type ScreenCaptureMode,
  type ScreenCaptureSettings,
  type ShortcutsSettings,
  type StorageItem,
  type TranscriptionMode,
  type UpdateCheckResult,
  type WindowsEngineKind,
} from "../model";
import {
  IconApple,
  IconCheck,
  IconClaude,
  IconClose,
  IconCopy,
  IconCpu,
  IconGemini,
  IconGitHub,
  IconKeyboard,
  IconList,
  IconLlamaCpp,
  IconLmStudio,
  IconMic,
  IconMonitor,
  IconOllama,
  IconOpenAi,
  IconRefresh,
  IconSber,
  IconShield,
  IconSliders,
  IconSparkles,
  IconTrash,
  IconUpload,
} from "./icons";
import { AiModelPicker } from "./AiModelPicker";
import { SelectMenu } from "./SelectMenu";
import {
  computeDownloadPercent,
  filterVisibleAsrModels,
  MicSelectors,
  resolveActiveMicInfo,
  sherpaEstimatedSizeMb,
  useAudioInputs,
  type AsrModelFilter,
} from "./settingsShared";

export type SettingsCategory =
  | "speech"
  | "screen"
  | "ai"
  | "templates"
  | "assistant"
  | "shortcuts"
  | "general"
  | "system";

const VALID_SETTINGS_CATEGORIES: ReadonlySet<string> = new Set<SettingsCategory>([
  "speech",
  "screen",
  "ai",
  "templates",
  "assistant",
  "shortcuts",
  "general",
  "system",
]);

function normalizeSettingsCategory(value: unknown): SettingsCategory {
  return typeof value === "string" && VALID_SETTINGS_CATEGORIES.has(value)
    ? (value as SettingsCategory)
    : "speech";
}

const MAC_KEY_SYMBOLS = new Set(["⌘", "⇧", "⌥", "⌃", "←", "→"]);

function eventToTauriShortcut(e: KeyboardEvent): string | null {
  const key = e.key;
  if (
    key === "Meta" ||
    key === "Control" ||
    key === "Shift" ||
    key === "Alt" ||
    key === "CapsLock" ||
    key === "Tab"
  ) {
    return null;
  }
  const hasPrimary = e.metaKey || e.ctrlKey;
  if (!hasPrimary && !e.altKey) {
    return null;
  }
  const mods: string[] = [];
  if (hasPrimary) mods.push("CmdOrCtrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");

  let normalizedKey = "";
  if (e.code.startsWith("Digit")) {
    normalizedKey = e.code.slice(5);
  } else if (e.code.startsWith("Key")) {
    normalizedKey = e.code.slice(3).toUpperCase();
  } else if (/^F([1-9]|1[0-2])$/.test(key)) {
    normalizedKey = key;
  } else if (key === " ") {
    normalizedKey = "Space";
  } else if (key.length === 1 && /[a-zA-Z0-9]/.test(key)) {
    normalizedKey = key.toUpperCase();
  } else {
    return null;
  }
  return [...mods, normalizedKey].join("+");
}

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

export interface SettingsModalProps {
  view: DesktopViewState;
  pendingDownload: boolean;
  initialCategory?: SettingsCategory;
  initialUpdateInfo?: UpdateCheckResult | null;
  onUpdateChecked?: (info: UpdateCheckResult) => void;
  onClose: () => void;
  requestCloseRef?: MutableRefObject<(() => void) | null>;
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
  requestCloseRef,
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
  const defaultScreen = defaultScreenCaptureSettings(view.engine.platform);
  const [category, setCategory] = useState<SettingsCategory>(() =>
    normalizeSettingsCategory(initialCategory),
  );

  useEffect(() => {
    setCategory(normalizeSettingsCategory(initialCategory));
  }, [initialCategory]);
  const [draft, setDraft] = useState<AppSettings>(() => ({
    ...view.settings,
    asr_engine: view.settings.asr_engine ?? "universal",
    screen_capture: {
      ...defaultScreen,
      ...(view.settings.screen_capture ?? {}),
    },
  }));
  const [vocabText, setVocabText] = useState(
    view.settings.custom_vocabulary.join(", "),
  );
  const [excludedApps, setExcludedApps] = useState<string[]>(
    () =>
      view.settings.screen_capture?.excluded_apps ?? [...DEFAULT_EXCLUDED_APPS],
  );
  const [excludedAppInput, setExcludedAppInput] = useState("");
  const [diskBudgetText, setDiskBudgetText] = useState(() =>
    String(view.settings.screen_capture?.disk_budget_mb ?? 500),
  );
  const [retentionDaysText, setRetentionDaysText] = useState(() =>
    String(view.settings.screen_capture?.filmstrip_retention_days ?? 14),
  );
  const [ruleKeywordsText, setRuleKeywordsText] = useState<Record<string, string>>(
    () => {
      const map: Record<string, string> = {};
      for (const rule of view.settings.ai.project_rules ?? []) {
        map[rule.id] = rule.match_keywords.join(", ");
      }
      return map;
    },
  );
  const [confirmDiscardOpen, setConfirmDiscardOpen] = useState(false);
  const [aiCheck, setAiCheck] = useState<AiConnectionCheck | null>(null);
  const [testingAi, setTestingAi] = useState(false);
  const [startingLlama, setStartingLlama] = useState(false);
  const [showLocalApiKey, setShowLocalApiKey] = useState(
    () => view.settings.ai.api_key.trim() !== "",
  );
  const [customAiModelMode, setCustomAiModelMode] = useState(false);
  const [localProbes, setLocalProbes] = useState<LocalAiProbe[]>([]);
  const [autoPickedModel, setAutoPickedModel] = useState<string | null>(null);
  const [modelFilter, setModelFilter] = useState<AsrModelFilter>("recommended");
  const audioInputs = useAudioInputs();
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const [recordingShortcutKey, setRecordingShortcutKey] = useState<
    keyof ShortcutsSettings | null
  >(null);
  const [unloadingModel, setUnloadingModel] = useState(false);
  const [selectedTemplateId, setSelectedTemplateId] = useState<string>(
    () =>
      (view.settings.ai.templates && view.settings.ai.templates[0]?.id) ??
      defaultAiTemplatesForLang(view.settings.ui_language)[0].id,
  );
  const [selectedRuleId, setSelectedRuleId] = useState<string | null>(
    () => view.settings.ai.project_rules?.[0]?.id ?? null,
  );
  const [aiConfigInput, setAiConfigInput] = useState("");
  const [aiConfigBusy, setAiConfigBusy] = useState(false);
  const [aiConfigError, setAiConfigError] = useState<string | null>(null);
  const [aiConfigProposal, setAiConfigProposal] =
    useState<AiConfigProposal | null>(null);
  const [aiConfigAppliedNote, setAiConfigAppliedNote] = useState<string | null>(
    null,
  );
  const [agentPrompt, setAgentPrompt] = useState<string | null>(null);
  const [agentPromptVisible, setAgentPromptVisible] = useState(false);
  const [agentPromptCopied, setAgentPromptCopied] = useState(false);
  const [mcpSnippet, setMcpSnippet] = useState<string | null>(null);
  const [mcpVisible, setMcpVisible] = useState(false);
  const [mcpCopied, setMcpCopied] = useState(false);
  const agentCopyTimerRef = useRef<number | null>(null);
  const mcpCopyTimerRef = useRef<number | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (contentRef.current) {
      contentRef.current.scrollTop = 0;
    }
  }, [category]);

  useEffect(() => {
    return () => {
      if (agentCopyTimerRef.current !== null) {
        window.clearTimeout(agentCopyTimerRef.current);
      }
      if (mcpCopyTimerRef.current !== null) {
        window.clearTimeout(mcpCopyTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (category !== "assistant") return;
    let active = true;
    void getAiConfigPrompt(draft.ui_language)
      .then((prompt) => {
        if (active) setAgentPrompt(prompt);
      })
      .catch(() => {});
    if (mcpSnippet === null) {
      void getMcpConfigSnippet()
        .then((snippet) => {
          if (active) setMcpSnippet(snippet);
        })
        .catch(() => {});
    }
    return () => {
      active = false;
    };
  }, [category, draft.ui_language, mcpSnippet]);

  async function runAiConfigProposal() {
    const text = aiConfigInput.trim();
    if (!text || aiConfigBusy) return;
    setAiConfigBusy(true);
    setAiConfigError(null);
    setAiConfigAppliedNote(null);
    try {
      const proposal = await proposeAiConfig(text, draft.ai);
      if (!mountedRef.current) return;
      setAiConfigProposal(proposal);
    } catch (err) {
      if (!mountedRef.current) return;
      setAiConfigError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setAiConfigBusy(false);
      }
    }
  }

  async function copyAgentPrompt() {
    try {
      const text = agentPrompt ?? (await getAiConfigPrompt(draft.ui_language));
      setAgentPrompt(text);
      await navigator.clipboard?.writeText(text);
      setAgentPromptCopied(true);
      if (agentCopyTimerRef.current !== null) {
        window.clearTimeout(agentCopyTimerRef.current);
      }
      agentCopyTimerRef.current = window.setTimeout(() => {
        agentCopyTimerRef.current = null;
        setAgentPromptCopied(false);
      }, 1800);
    } catch {
      // Clipboard write may fail in headless tests
    }
  }

  function applyAiConfigProposal() {
    if (!aiConfigProposal) return;
    const next = aiConfigProposal.next_settings;
    setDraft(next);
    setVocabText(next.custom_vocabulary.join(", "));
    setExcludedApps(
      next.screen_capture?.excluded_apps ?? [...DEFAULT_EXCLUDED_APPS],
    );
    setDiskBudgetText(String(next.screen_capture?.disk_budget_mb ?? 500));
    setRetentionDaysText(
      String(next.screen_capture?.filmstrip_retention_days ?? 14),
    );
    const nextKeywordsMap: Record<string, string> = {};
    for (const rule of next.ai.project_rules ?? []) {
      nextKeywordsMap[rule.id] = rule.match_keywords.join(", ");
    }
    setRuleKeywordsText(nextKeywordsMap);
    if (next.ai.templates && next.ai.templates.length > 0) {
      setSelectedTemplateId(next.ai.templates[next.ai.templates.length - 1].id);
    }
    if (next.ai.project_rules && next.ai.project_rules.length > 0) {
      setSelectedRuleId(
        next.ai.project_rules[next.ai.project_rules.length - 1].id,
      );
    }
    setAiConfigProposal(null);
    setAiConfigInput("");
    setAiConfigAppliedNote(s.aiConfigApplied);
  }

  async function copyMcpConfig() {
    try {
      const text = mcpSnippet ?? (await getMcpConfigSnippet());
      setMcpSnippet(text);
      await navigator.clipboard?.writeText(text);
      setMcpCopied(true);
      if (mcpCopyTimerRef.current !== null) {
        window.clearTimeout(mcpCopyTimerRef.current);
      }
      mcpCopyTimerRef.current = window.setTimeout(() => {
        mcpCopyTimerRef.current = null;
        setMcpCopied(false);
      }, 1800);
    } catch {
      // Clipboard write may fail in headless tests
    }
  }

  useEffect(() => {
    if (!recordingShortcutKey) return;
    const onCapture = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecordingShortcutKey(null);
        return;
      }
      const combo = eventToTauriShortcut(event);
      if (!combo) return;
      setDraft((prev) => ({
        ...prev,
        shortcuts: {
          ...DEFAULT_SHORTCUTS_SETTINGS,
          ...(prev.shortcuts ?? {}),
          [recordingShortcutKey]: combo,
        },
      }));
      setRecordingShortcutKey(null);
    };
    window.addEventListener("keydown", onCapture, true);
    return () => window.removeEventListener("keydown", onCapture, true);
  }, [recordingShortcutKey]);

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
  const cleanupDialogRef = useRef<HTMLDivElement>(null);
  const aiTestSeqRef = useRef(0);
  const autoFetchTimerRef = useRef<number | null>(null);
  const probedLocalUrlsRef = useRef<Set<string>>(new Set());
  const lastProviderKeyRef = useRef<Partial<Record<AiProvider, string>>>({});
  const draftAiRef = useRef(draft.ai);
  draftAiRef.current = draft.ai;
  const prevSyncedRef = useRef({
    model_id: view.settings.model_id,
    asr_engine: view.settings.asr_engine ?? "universal",
    managed_gguf_path: view.settings.ai.managed_gguf_path,
  });

  useEffect(() => {
    const nextEngine = view.settings.asr_engine ?? "universal";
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
    if (!hasChangesRef.current) {
      rebaseBaselinePendingRef.current = true;
    }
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
      if (provider === "disabled" || provider === "apple_intelligence") {
        return {
          ...prev,
          ai: {
            ...prev.ai,
            provider,
            ...(provider === "apple_intelligence" ? { model: "apple-intelligence" } : {}),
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
    const currentEngine: AsrEngine = draft.asr_engine ?? "universal";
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

  const executeAiCheck = async (targetAi: AiSettings, background = false) => {
    if (autoFetchTimerRef.current !== null) {
      window.clearTimeout(autoFetchTimerRef.current);
      autoFetchTimerRef.current = null;
    }
    const seq = ++aiTestSeqRef.current;
    setTestingAi(true);
    setAiCheck(null);
    try {
      const res = await Promise.resolve(testAiConnection(targetAi));
      if (!mountedRef.current || !res || seq !== aiTestSeqRef.current) return;
      setAiCheck(res);
      if (background && !hasChangesRef.current) {
        rebaseBaselinePendingRef.current = true;
      }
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
          const profiles = withSnapshottedProfile(prev.ai, res.models, true);
          const nextModel = pickedModel ?? prev.ai.model;
          if (pickedModel) {
            profiles[aiProfileKey(prev.ai.provider, prev.ai.base_url)] = {
              base_url: prev.ai.base_url,
              model: nextModel,
              api_key: prev.ai.api_key,
              cached_models: res.models,
              verified: true,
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
      } else if (res.ok) {
        setDraft((prev) => ({
          ...prev,
          ai: {
            ...prev.ai,
            profiles: withSnapshottedProfile(prev.ai, undefined, true),
          },
        }));
      } else {
        setDraft((prev) => ({
          ...prev,
          ai: {
            ...prev.ai,
            profiles: withSnapshottedProfile(prev.ai, undefined, false),
          },
        }));
      }
    } catch (err) {
      if (seq === aiTestSeqRef.current) {
        setAiCheck({
          ok: false,
          message: err instanceof Error ? err.message : String(err),
          models: [],
        });
        setDraft((prev) => ({
          ...prev,
          ai: {
            ...prev.ai,
            profiles: withSnapshottedProfile(prev.ai, undefined, false),
          },
        }));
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

        if (!hasChangesRef.current) {
          rebaseBaselinePendingRef.current = true;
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
              verified: true,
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
      void executeAiCheck(draftAiRef.current, true);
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
      if (!mountedRef.current) return;
      if (ok !== false) {
        probedLocalUrlsRef.current.delete(
          nextBaseUrl.replace(/\/+$/, "").toLowerCase(),
        );
        const filename = effectiveGgufPath.split(/[/\\]/).pop() ?? "";
        const inferredModel = filename.replace(/\.gguf$/i, "").trim();
        updateAi({
          provider: "local",
          base_url: nextBaseUrl,
          model: draft.ai.model.trim() || inferredModel || "local-model",
          managed_gguf_path: effectiveGgufPath,
        });
      }
    } catch {
      // Errors are surfaced by parent state actionError.
    } finally {
      if (mountedRef.current) {
        setStartingLlama(false);
      }
    }
  };

  const runUpdateCheck = async () => {
    setCheckingUpdates(true);
    setUpdateError(null);
    try {
      const res = await checkUpdates();
      if (!mountedRef.current) return;
      setUpdateInfo(res);
      onUpdateChecked?.(res);
    } catch (err) {
      if (!mountedRef.current) return;
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setCheckingUpdates(false);
      }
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
      if (!mountedRef.current) return;
      setUpdateRestarting(true);
    } catch (err) {
      if (!mountedRef.current) return;
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setInstallingUpdate(false);
      }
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
      if (!mountedRef.current) return;
      setStorageItems(items);
    } catch (err) {
      if (!mountedRef.current) return;
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setCleanupLoading(false);
      }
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
      let ok = true;
      if (onDeleteStorageItems) {
        const res = await onDeleteStorageItems(selectedCleanupIds);
        ok = res !== false;
      } else {
        await deleteStorageItems(selectedCleanupIds);
      }
      if (!mountedRef.current || !ok) return;
      setCleanupOpen(false);
      setConfirmingDelete(false);
      setSelectedCleanupIds([]);
    } catch (err) {
      if (!mountedRef.current) return;
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setDeletingStorage(false);
      }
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
  const downloadPercent = computeDownloadPercent(download);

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

  const clampInt = (raw: string, min: number, max: number, fallback: number) => {
    const parsed = Math.round(Number(raw.trim()));
    if (!Number.isFinite(parsed)) return fallback;
    return Math.min(max, Math.max(min, parsed));
  };

  const parseKeywords = (raw: string): string[] =>
    raw
      .split(",")
      .map((k) => k.trim())
      .filter((k) => k.length > 0);

  const initialSnapshotRef = useRef<string | null>(null);
  const rebaseBaselinePendingRef = useRef(false);
  const hasChangesRef = useRef(false);

  const currentSnapshot = JSON.stringify({
    draft,
    vocabText,
    excludedApps,
    excludedAppInput,
    diskBudgetText,
    retentionDaysText,
    ruleKeywordsText,
  });

  if (initialSnapshotRef.current === null || rebaseBaselinePendingRef.current) {
    initialSnapshotRef.current = currentSnapshot;
    rebaseBaselinePendingRef.current = false;
  }

  const hasChanges = currentSnapshot !== initialSnapshotRef.current;
  hasChangesRef.current = hasChanges;

  const lastExternalSettingsJsonRef = useRef<string>(
    JSON.stringify(view.settings),
  );
  useEffect(() => {
    const incomingJson = JSON.stringify(view.settings);
    if (incomingJson === lastExternalSettingsJsonRef.current) {
      return;
    }
    lastExternalSettingsJsonRef.current = incomingJson;
    if (hasChangesRef.current) {
      return;
    }
    const nextScreen = {
      ...defaultScreenCaptureSettings(view.engine.platform),
      ...(view.settings.screen_capture ?? {}),
    };
    const nextRuleKeywords: Record<string, string> = {};
    for (const rule of view.settings.ai.project_rules ?? []) {
      nextRuleKeywords[rule.id] = rule.match_keywords.join(", ");
    }
    rebaseBaselinePendingRef.current = true;
    setDraft({
      ...view.settings,
      asr_engine: view.settings.asr_engine ?? "universal",
      screen_capture: nextScreen,
    });
    setVocabText(view.settings.custom_vocabulary.join(", "));
    setExcludedApps(nextScreen.excluded_apps ?? [...DEFAULT_EXCLUDED_APPS]);
    setDiskBudgetText(String(nextScreen.disk_budget_mb ?? 500));
    setRetentionDaysText(String(nextScreen.filmstrip_retention_days ?? 14));
    setRuleKeywordsText(nextRuleKeywords);
    const nextTemplates =
      view.settings.ai.templates && view.settings.ai.templates.length > 0
        ? view.settings.ai.templates
        : defaultAiTemplatesForLang(view.settings.ui_language);
    setSelectedTemplateId((prev) =>
      nextTemplates.some((t) => t.id === prev) ? prev : nextTemplates[0].id,
    );
    const nextRules = view.settings.ai.project_rules ?? [];
    setSelectedRuleId((prev) =>
      prev && nextRules.some((r) => r.id === prev)
        ? prev
        : (nextRules[0]?.id ?? null),
    );
  }, [view.settings, view.engine.platform]);

  const requestClose = () => {
    if (hasChangesRef.current) {
      setConfirmDiscardOpen(true);
      return;
    }
    onClose();
  };

  useEffect(() => {
    if (!requestCloseRef) return;
    requestCloseRef.current = () => {
      if (cleanupOpen) {
        if (!deletingStorage) {
          setCleanupOpen(false);
          setConfirmingDelete(false);
        }
        return;
      }
      if (hasChangesRef.current) {
        setConfirmDiscardOpen(true);
        return;
      }
      onClose();
    };
    return () => {
      requestCloseRef.current = null;
    };
  }, [requestCloseRef, cleanupOpen, deletingStorage, onClose]);

  const saveAndClose = async () => {
    const custom_vocabulary = vocabText
      .split(/[\n,;]+/)
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
    const pendingExcluded = parseExcludedTokens(excludedAppInput);
    const excluded_apps = mergeExcludedApps(excludedApps, pendingExcluded);
    const currentEngine: AsrEngine = draft.asr_engine ?? "universal";
    const resolvedRules = (draft.ai.project_rules ?? []).map((rule) =>
      rule.id in ruleKeywordsText
        ? { ...rule, match_keywords: parseKeywords(ruleKeywordsText[rule.id]) }
        : rule,
    );
    const finalAi: AiSettings = {
      ...draft.ai,
      project_rules: resolvedRules,
      profiles: withSnapshottedProfile(draft.ai, aiCheck?.models),
      recent_models:
        draft.ai.provider !== "disabled"
          ? recordRecentModel(draft.ai.recent_models, draft.ai.model)
          : (draft.ai.recent_models ?? []),
    };
    const finalScreen: ScreenCaptureSettings = {
      ...defaultScreen,
      ...(draft.screen_capture ?? {}),
      excluded_apps,
      disk_budget_mb: clampInt(diskBudgetText, 50, 10000, 500),
      filmstrip_retention_days: clampInt(retentionDaysText, 1, 365, 14),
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
        setConfirmDiscardOpen(false);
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
        if (confirmDiscardOpen) {
          setConfirmDiscardOpen(false);
          return;
        }
        if (hasChanges) {
          setConfirmDiscardOpen(true);
          return;
        }
        onClose();
        return;
      }
      if (event.key === "Tab") {
        const activeEl = document.activeElement;
        if (
          activeEl instanceof Element &&
          activeEl.closest(".select-menu__popover, .ai-model-picker-popover") !== null
        ) {
          return;
        }
        const container = cleanupOpen ? cleanupDialogRef.current : dialogRef.current;
        if (!container) return;
        const focusables = Array.from(
          container.querySelectorAll<HTMLElement>(
            'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
          ),
        ).filter((el) => el.offsetParent !== null);
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (!container.contains(document.activeElement)) {
          event.preventDefault();
          first.focus();
        } else if (event.shiftKey && document.activeElement === first) {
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
  }, [onClose, cleanupOpen, deletingStorage, confirmDiscardOpen, hasChanges]);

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

  const activeEngine: AsrEngine = draft.asr_engine ?? "universal";
  const isUniversal = activeEngine === "universal";
  const isGigaAm = activeEngine === "giga_am";
  const activeEngineReady = isActiveEngineFound({
    ...view,
    settings: draft,
  });
  const activeEnginePath = isUniversal
    ? "transcribe-cpp"
    : isGigaAm
      ? view.engine.sherpa_path
      : view.engine.whisper_path;
  const visibleModels = filterVisibleAsrModels(
    activeEngine,
    modelFilter,
    draft.model_id,
    view.engine.installed_models,
  );

  const { isBluetooth: activeMicIsBluetooth } = resolveActiveMicInfo(
    audioInputs,
    draft.preferred_microphone,
  );

  const activeAiPresets =
    draft.ai.provider === "disabled" || draft.ai.provider === "apple_intelligence"
      ? []
      : AI_PRESETS[draft.ai.provider];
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
    { id: "templates", label: s.categories.templates, icon: <IconList /> },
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
    { id: "assistant", label: s.categories.assistant, icon: <IconCpu /> },
  ];

  const currentVersion = updateInfo?.current_version ?? APP_VERSION;

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={s.dialogLabel}
      onClick={(e) => {
        if (e.target === e.currentTarget && !cleanupOpen) requestClose();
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
            onClick={requestClose}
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

          <div className="settings-content" ref={contentRef} role="tabpanel">
            {category === "speech" && (
              <>
                <section className="settings-card">
                  <h3>{s.asrEngineLabel}</h3>
                  <div className="settings-row">
                    {(["universal", "whisper", "giga_am"] as AsrEngine[]).map((engineId) => (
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
                          {engineId === "universal" ? (
                            <IconCpu />
                          ) : engineId === "giga_am" ? (
                            <IconSber />
                          ) : (
                            <IconOpenAi />
                          )}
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
                    <h3>
                      {isUniversal
                        ? s.universalEngineHeading
                        : isGigaAm
                          ? s.gigaAmHeading
                          : s.engineHeading}
                    </h3>
                    <span
                      className={`engine-status-badge ${
                        activeEngineReady ? "is-ready" : "is-missing"
                      }`}
                    >
                      <span className="status-dot" aria-hidden="true" />
                      <span>
                        {isUniversal
                          ? s.universalBuiltInBadge
                          : activeEngineReady
                            ? s.engineStatusReady
                            : s.engineStatusMissing}
                      </span>
                    </span>
                  </div>

                  {isUniversal ? (
                    <>
                      <div className="settings-grid-2">
                        <div className="settings-field">
                          <span>{s.modelUnloadLabel}</span>
                          <SelectMenu
                            ariaLabel={s.modelUnloadLabel}
                            value={String(draft.model_unload_timeout_secs ?? 300)}
                            options={[
                              { value: "0", label: s.modelUnloadOptions["0"] },
                              { value: "120", label: s.modelUnloadOptions["120"] },
                              { value: "300", label: s.modelUnloadOptions["300"] },
                              { value: "900", label: s.modelUnloadOptions["900"] },
                            ]}
                            onChange={(val) =>
                              setDraft({
                                ...draft,
                                model_unload_timeout_secs: Number(val),
                              })
                            }
                          />
                        </div>
                        <div className="settings-field">
                          <span>{s.customGgufLabel}</span>
                          <div className="settings-row">
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() => {
                                void pickCustomGgufModel()
                                  .then((picked) => {
                                    if (picked) {
                                      setDraft((prev) => ({
                                        ...prev,
                                        custom_gguf_model_path: picked,
                                      }));
                                    }
                                  })
                                  .catch(() => {});
                              }}
                            >
                              <span>{s.customGgufChooseBtn}</span>
                            </button>
                            {draft.custom_gguf_model_path && (
                              <button
                                type="button"
                                className="btn btn--ghost btn--compact"
                                onClick={() =>
                                  setDraft((prev) => ({
                                    ...prev,
                                    custom_gguf_model_path: null,
                                  }))
                                }
                              >
                                <span>{s.customGgufClearBtn}</span>
                              </button>
                            )}
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              disabled={unloadingModel}
                              onClick={() => {
                                setUnloadingModel(true);
                                void unloadAsrModel().finally(() =>
                                  setUnloadingModel(false),
                                );
                              }}
                            >
                              <span>{s.unloadNowBtn}</span>
                            </button>
                          </div>
                        </div>
                      </div>
                      {draft.custom_gguf_model_path && (
                        <div className="settings-path-row">
                          <span>GGUF</span>
                          <code>{draft.custom_gguf_model_path}</code>
                        </div>
                      )}
                    </>
                  ) : (
                    <>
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
                    </>
                  )}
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
                  {isUniversal && (
                    <div
                      className="model-filter-pills"
                      role="tablist"
                      aria-label={s.modelHeading}
                    >
                      {(
                        [
                          ["recommended", s.modelFilterRecommended],
                          ["ru", s.modelFilterRu],
                          ["all", s.modelFilterAll],
                        ] as const
                      ).map(([key, label]) => (
                        <button
                          key={key}
                          type="button"
                          role="tab"
                          aria-selected={modelFilter === key}
                          className={`btn btn--compact ${
                            modelFilter === key ? "btn--primary" : "btn--ghost"
                          }`}
                          onClick={() => setModelFilter(key)}
                        >
                          <span>{label}</span>
                        </button>
                      ))}
                    </div>
                  )}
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
                                      custom_gguf_model_path: null,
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

                  <label className="settings-toggle">
                    <span>
                      <strong>{s.removeFillersLabel}</strong>
                      <small>{s.removeFillersHint}</small>
                    </span>
                    <input
                      type="checkbox"
                      className="settings-switch"
                      checked={draft.remove_filler_words ?? false}
                      onChange={(e) =>
                        setDraft({ ...draft, remove_filler_words: e.target.checked })
                      }
                    />
                  </label>
                </section>

                {audioInputs.length > 0 && (
                  <section className="settings-card">
                    <h3>{s.micHeading}</h3>
                    <MicSelectors
                      audioInputs={audioInputs}
                      platform={view.engine.platform}
                      preferredMicrophone={draft.preferred_microphone}
                      clamshellMicrophone={draft.clamshell_microphone}
                      preferredLabel={s.micPreferredLabel}
                      clamshellLabel={s.micClamshellLabel}
                      systemDefaultLabel={s.micSystemDefault}
                      bluetoothWarning={s.micBluetoothWarning}
                      showBluetoothWarning={activeMicIsBluetooth}
                      onChangePreferred={(val) =>
                        setDraft({ ...draft, preferred_microphone: val })
                      }
                      onChangeClamshell={(val) =>
                        setDraft({ ...draft, clamshell_microphone: val })
                      }
                    />
                  </section>
                )}
              </>
            )}

            {category === "ai" && (
              <>
                <section className="settings-card">
                  <h3>{s.aiHeading}</h3>
                <div className="settings-field">
                  <span>{s.aiProviderLabel}</span>
                  <div className="settings-row ai-provider-row">
                    {(
                      view.engine.platform === "macos"
                        ? (["disabled", "apple_intelligence", "local", "cloud"] as AiProvider[])
                        : (["disabled", "local", "cloud"] as AiProvider[])
                    ).map((provider) => (
                      <button
                        key={provider}
                        type="button"
                        className={`btn btn--compact ${
                          provider !== "disabled" ? "ai-preset-btn " : ""
                        }${
                          draft.ai.provider === provider
                            ? "btn--primary"
                            : "btn--ghost"
                        }`}
                        onClick={() => selectAiProvider(provider)}
                      >
                        {provider === "apple_intelligence" && (
                          <span className="ai-preset-btn__icon" aria-hidden="true">
                            <IconApple />
                          </span>
                        )}
                        {provider === "local" && (
                          <span className="ai-provider-fan" aria-hidden="true">
                            <span className="ai-provider-fan__tile"><IconOllama /></span>
                            <span className="ai-provider-fan__tile"><IconLmStudio /></span>
                            <span className="ai-provider-fan__tile"><IconLlamaCpp /></span>
                          </span>
                        )}
                        {provider === "cloud" && (
                          <span className="ai-provider-fan" aria-hidden="true">
                            <span className="ai-provider-fan__tile"><IconOpenAi /></span>
                            <span className="ai-provider-fan__tile"><IconClaude /></span>
                            <span className="ai-provider-fan__tile"><IconGemini /></span>
                          </span>
                        )}
                        <span>{s.aiProviders[provider]}</span>
                      </button>
                    ))}
                  </div>
                </div>

                {draft.ai.provider === "apple_intelligence" && (
                  <>
                    <p
                      className={`settings-ai-status ${
                        view.engine.apple_intelligence_available ? "is-ok" : "is-warn"
                      }`}
                    >
                      {view.engine.apple_intelligence_available
                        ? s.appleAiAvailable
                        : s.appleAiUnavailable}
                    </p>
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
                  </>
                )}

                {draft.ai.provider !== "disabled" &&
                  draft.ai.provider !== "apple_intelligence" && (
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
                          const presetKey = aiProfileKey(
                            draft.ai.provider,
                            preset.base_url,
                          );
                          const hasSavedCloudKey =
                            draft.ai.provider === "cloud" &&
                            ((active && draft.ai.api_key.trim() !== "") ||
                              Boolean(
                                draft.ai.profiles?.[presetKey]?.api_key?.trim(),
                              ));
                          const showStatusDot = isLive || hasSavedCloudKey;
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
                              {showStatusDot && (
                                <span
                                  className="ai-preset-btn__live-dot"
                                  aria-label={
                                    isLive ? s.localDetectedBadge : undefined
                                  }
                                />
                              )}
                            </button>
                          );
                        })}
                      </div>
                      {draft.ai.provider === "cloud" && (
                        <small className="settings-note">{s.aiMultiKeyHint}</small>
                      )}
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
                      <div className="settings-field">
                        <span className="ai-field-head">
                          <span>{s.aiApiKeyLabel}</span>
                          {(testingAi || aiCheck !== null) && (
                            <span
                              className={`ai-conn-pill ${
                                testingAi
                                  ? "is-busy"
                                  : aiCheck?.ok
                                    ? "is-ok"
                                    : "is-error"
                              }`}
                              title={aiCheck?.message}
                            >
                              <span className="ai-conn-pill__dot" aria-hidden="true" />
                              <span>
                                {testingAi
                                  ? s.aiTesting
                                  : aiCheck?.ok
                                    ? aiCheck.message
                                    : s.aiConnectionError}
                              </span>
                            </span>
                          )}
                        </span>
                        <div className="ai-input-action-row">
                          <input
                            type="password"
                            aria-label={s.aiApiKeyLabel}
                            placeholder={s.aiApiKeyPlaceholder}
                            value={draft.ai.api_key}
                            onChange={(e) => updateAi({ api_key: e.target.value })}
                          />
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            disabled={testingAi}
                            onClick={() => void runAiTest()}
                          >
                            <span>{testingAi ? s.aiTesting : s.aiTestBtn}</span>
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="ai-local-check-bar">
                        <button
                          type="button"
                          className="btn-link"
                          onClick={() => setShowLocalApiKey(true)}
                        >
                          {s.aiApiKeyOptionalToggle}
                        </button>
                        <div className="ai-local-check-bar__right">
                          {(testingAi || aiCheck !== null) && (
                            <span
                              className={`ai-conn-pill ${
                                testingAi
                                  ? "is-busy"
                                  : aiCheck?.ok
                                    ? "is-ok"
                                    : "is-error"
                              }`}
                              title={aiCheck?.message}
                            >
                              <span className="ai-conn-pill__dot" aria-hidden="true" />
                              <span>
                                {testingAi
                                  ? s.aiTesting
                                  : aiCheck?.ok
                                    ? aiCheck.message
                                    : s.aiConnectionError}
                              </span>
                            </span>
                          )}
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            disabled={testingAi}
                            onClick={() => void runAiTest()}
                          >
                            <span>{testingAi ? s.aiTesting : s.aiTestBtn}</span>
                          </button>
                        </div>
                      </div>
                    )}

                    {aiCheck !== null && !aiCheck.ok && (
                      <p className="settings-ai-status is-error">
                        {aiCheck.message}
                      </p>
                    )}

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
                                  <small>{s.llamaCatalogSummaries[item.id] ?? item.summary}</small>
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

            {category === "templates" && (() => {
              const templates: AiTemplate[] =
                draft.ai.templates && draft.ai.templates.length > 0
                  ? draft.ai.templates
                  : defaultAiTemplatesForLang(draft.ui_language).map((t) => ({
                      ...t,
                    }));
              const activeTpl =
                templates.find((t) => t.id === selectedTemplateId) ??
                templates[0];
              const updateTemplates = (next: AiTemplate[]) =>
                updateAi({ templates: next });
              const patchActiveTpl = (patch: Partial<AiTemplate>) => {
                if (!activeTpl) return;
                updateTemplates(
                  templates.map((t) =>
                    t.id === activeTpl.id ? { ...t, ...patch } : t,
                  ),
                );
              };

              const projectRules: AiProjectRule[] = draft.ai.project_rules ?? [];
              const activeRule =
                projectRules.find((r) => r.id === selectedRuleId) ??
                projectRules[0] ??
                null;
              const updateRules = (next: AiProjectRule[]) =>
                updateAi({ project_rules: next });
              const patchActiveRule = (patch: Partial<AiProjectRule>) => {
                if (!activeRule) return;
                updateRules(
                  projectRules.map((r) =>
                    r.id === activeRule.id ? { ...r, ...patch } : r,
                  ),
                );
              };

              return (
                <>
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.aiTemplatesHeading}</h3>
                      <div className="template-toolbar">
                        <button
                          type="button"
                          className="template-icon-btn template-icon-btn--accent"
                          aria-label={s.aiTemplatesAddBtn}
                          data-tooltip={s.aiTemplatesAddBtn}
                          onClick={() => {
                            const id = `tpl_${Date.now().toString(36)}`;
                            const created: AiTemplate = {
                              id,
                              name:
                                draft.ui_language === "en"
                                  ? "New Template"
                                  : "Новый шаблон",
                              filename: "custom.md",
                              prompt: "",
                              run_by_default: false,
                            };
                            updateTemplates([...templates, created]);
                            setSelectedTemplateId(id);
                          }}
                        >
                          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
                            <path
                              d="M7 2.5 V11.5 M2.5 7 H11.5"
                              fill="none"
                              stroke="currentColor"
                              strokeWidth="1.8"
                              strokeLinecap="round"
                            />
                          </svg>
                        </button>
                        <button
                          type="button"
                          className="template-icon-btn"
                          aria-label={s.aiTemplatesImportBtn}
                          data-tooltip={s.aiTemplatesImportBtn}
                          onClick={() => {
                            void pickTemplateMarkdown()
                              .then((file) => {
                                if (!mountedRef.current || !file) return;
                                const id = `tpl_${Date.now().toString(36)}`;
                                const created: AiTemplate = {
                                  id,
                                  name: file.name,
                                  filename: file.filename,
                                  prompt:
                                    draft.ui_language === "en"
                                      ? `Produce a Markdown document following this exact structure and style:\n\n${file.content}`
                                      : `Сформируй Markdown-документ строго по этой структуре и стилю:\n\n${file.content}`,
                                  run_by_default: false,
                                };
                                setDraft((prev) => {
                                  const cur =
                                    prev.ai.templates && prev.ai.templates.length > 0
                                      ? prev.ai.templates
                                      : defaultAiTemplatesForLang(prev.ui_language).map((t) => ({
                                          ...t,
                                        }));
                                  return {
                                    ...prev,
                                    ai: {
                                      ...prev.ai,
                                      templates: [...cur, created],
                                    },
                                  };
                                });
                                setSelectedTemplateId(id);
                              })
                              .catch(() => {});
                          }}
                        >
                          <IconUpload />
                        </button>
                        <button
                          type="button"
                          className="template-icon-btn"
                          aria-label={s.aiTemplatesResetBtn}
                          data-tooltip={s.aiTemplatesResetBtn}
                          onClick={() => {
                            const fresh = defaultAiTemplatesForLang(
                              draft.ui_language,
                            );
                            updateTemplates(fresh);
                            setSelectedTemplateId(fresh[0].id);
                          }}
                        >
                          <IconRefresh />
                        </button>
                        {activeTpl && templates.length > 1 && (
                          <button
                            type="button"
                            className="template-icon-btn template-icon-btn--danger"
                            aria-label={s.aiTemplatesDeleteBtn}
                            data-tooltip={s.aiTemplatesDeleteBtn}
                            onClick={() => {
                              const remaining = templates.filter(
                                (t) => t.id !== activeTpl.id,
                              );
                              updateTemplates(remaining);
                              setSelectedTemplateId(remaining[0]?.id ?? "");
                            }}
                          >
                            <IconTrash />
                          </button>
                        )}
                      </div>
                    </div>
                    <p className="settings-note">{s.aiTemplatesDesc}</p>

                    <div
                      className="template-pill-list"
                      role="tablist"
                      aria-label={s.aiTemplatesHeading}
                    >
                      {templates.map((tpl) => (
                        <button
                          key={tpl.id}
                          type="button"
                          role="tab"
                          aria-selected={activeTpl?.id === tpl.id}
                          className={`btn btn--compact ${
                            activeTpl?.id === tpl.id ? "btn--primary" : "btn--ghost"
                          }`}
                          onClick={() => setSelectedTemplateId(tpl.id)}
                        >
                          <span>{tpl.name || tpl.filename}</span>
                          {tpl.run_by_default && (
                            <span
                              className="template-pill-dot"
                              aria-hidden="true"
                            />
                          )}
                        </button>
                      ))}
                    </div>

                    {activeTpl && (
                      <div className="template-editor">
                        <div className="settings-grid-2">
                          <label className="settings-field">
                            <span>{s.aiTemplateNameLabel}</span>
                            <input
                              type="text"
                              value={activeTpl.name}
                              onChange={(e) =>
                                patchActiveTpl({ name: e.target.value })
                              }
                            />
                          </label>
                          <label className="settings-field">
                            <span>{s.aiTemplateFilenameLabel}</span>
                            <input
                              type="text"
                              value={activeTpl.filename}
                              placeholder="summary.md"
                              onChange={(e) =>
                                patchActiveTpl({ filename: e.target.value })
                              }
                            />
                          </label>
                        </div>

                        <label className="settings-field">
                          <span>{s.aiTemplatePromptLabel}</span>
                          <textarea
                            className="template-prompt-textarea"
                            rows={7}
                            placeholder={s.aiTemplatePromptPlaceholder}
                            value={activeTpl.prompt}
                            onChange={(e) =>
                              patchActiveTpl({ prompt: e.target.value })
                            }
                          />
                        </label>

                        <label className="settings-toggle">
                          <span>
                            <strong>{s.aiTemplateDefaultLabel}</strong>
                            <small>{s.aiTemplateDefaultHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={activeTpl.run_by_default}
                            onChange={(e) =>
                              patchActiveTpl({
                                run_by_default: e.target.checked,
                              })
                            }
                          />
                        </label>
                      </div>
                    )}
                  </section>

                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.aiRulesHeading}</h3>
                      <div className="template-toolbar">
                        <button
                          type="button"
                          className="template-icon-btn template-icon-btn--accent"
                          aria-label={s.aiRulesAddBtn}
                          data-tooltip={s.aiRulesAddBtn}
                          onClick={() => {
                            const id = `rule_${Date.now().toString(36)}`;
                            const defaultTplIds = templates
                              .filter((t) => t.run_by_default)
                              .map((t) => t.id);
                            const created: AiProjectRule = {
                              id,
                              name:
                                draft.ui_language === "en"
                                  ? "New Project"
                                  : "Новый проект",
                              enabled: true,
                              match_keywords: [],
                              template_ids:
                                defaultTplIds.length > 0
                                  ? defaultTplIds
                                  : templates.slice(0, 1).map((t) => t.id),
                              export_folder: null,
                              auto_export: true,
                            };
                            updateRules([...projectRules, created]);
                            setRuleKeywordsText((prev) => ({
                              ...prev,
                              [id]: "",
                            }));
                            setSelectedRuleId(id);
                          }}
                        >
                          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
                            <path
                              d="M7 2.5 V11.5 M2.5 7 H11.5"
                              fill="none"
                              stroke="currentColor"
                              strokeWidth="1.8"
                              strokeLinecap="round"
                            />
                          </svg>
                        </button>
                        {activeRule && (
                          <button
                            type="button"
                            className="template-icon-btn template-icon-btn--danger"
                            aria-label={s.aiRuleDeleteBtn}
                            data-tooltip={s.aiRuleDeleteBtn}
                            onClick={() => {
                              const remaining = projectRules.filter(
                                (r) => r.id !== activeRule.id,
                              );
                              updateRules(remaining);
                              setSelectedRuleId(remaining[0]?.id ?? null);
                            }}
                          >
                            <IconTrash />
                          </button>
                        )}
                      </div>
                    </div>
                    <p className="settings-note">{s.aiRulesDesc}</p>

                    {projectRules.length === 0 ? (
                      <p className="settings-note">{s.aiRulesEmpty}</p>
                    ) : (
                      <>
                        <div className="template-pill-list">
                          {projectRules.map((rule) => (
                            <button
                              key={rule.id}
                              type="button"
                              className={`btn btn--compact ${
                                activeRule?.id === rule.id
                                  ? "btn--primary"
                                  : "btn--ghost"
                              }`}
                              onClick={() => setSelectedRuleId(rule.id)}
                            >
                              <span>{rule.name || rule.id}</span>
                              {rule.enabled && (
                                <span
                                  className="template-pill-dot"
                                  aria-hidden="true"
                                />
                              )}
                            </button>
                          ))}
                        </div>

                        {activeRule && (
                          <div className="template-editor project-rule-card">
                            <div className="settings-grid-2">
                              <label className="settings-field">
                                <span>{s.aiRuleNameLabel}</span>
                                <input
                                  type="text"
                                  placeholder={s.aiRuleNamePlaceholder}
                                  value={activeRule.name}
                                  onChange={(e) =>
                                    patchActiveRule({ name: e.target.value })
                                  }
                                />
                              </label>
                              <label className="settings-field">
                                <span>{s.aiRuleKeywordsLabel}</span>
                                <input
                                  type="text"
                                  placeholder={s.aiRuleKeywordsPlaceholder}
                                  value={
                                    ruleKeywordsText[activeRule.id] ??
                                    activeRule.match_keywords.join(", ")
                                  }
                                  onChange={(e) => {
                                    const raw = e.target.value;
                                    setRuleKeywordsText((prev) => ({
                                      ...prev,
                                      [activeRule.id]: raw,
                                    }));
                                  }}
                                  onBlur={(e) => {
                                    const parsed = parseKeywords(e.target.value);
                                    setRuleKeywordsText((prev) => ({
                                      ...prev,
                                      [activeRule.id]: parsed.join(", "),
                                    }));
                                    patchActiveRule({
                                      match_keywords: parsed,
                                    });
                                  }}
                                />
                              </label>
                            </div>

                            <label className="settings-toggle">
                              <span>
                                <strong>{s.aiRuleEnabledLabel}</strong>
                              </span>
                              <input
                                type="checkbox"
                                className="settings-switch"
                                checked={activeRule.enabled}
                                onChange={(e) =>
                                  patchActiveRule({
                                    enabled: e.target.checked,
                                  })
                                }
                              />
                            </label>

                            <div className="settings-field">
                              <span>{s.aiRuleTemplatesLabel}</span>
                              <div className="project-rule-templates">
                                {templates.map((tpl) => {
                                  const checked = activeRule.template_ids.includes(
                                    tpl.id,
                                  );
                                  return (
                                    <label
                                      key={tpl.id}
                                      className={`project-rule-tpl-chip${
                                        checked ? " is-selected" : ""
                                      }`}
                                    >
                                      <input
                                        type="checkbox"
                                        checked={checked}
                                        onChange={(e) => {
                                          const nextIds = e.target.checked
                                            ? [...activeRule.template_ids, tpl.id]
                                            : activeRule.template_ids.filter(
                                                (id) => id !== tpl.id,
                                              );
                                          patchActiveRule({
                                            template_ids: nextIds,
                                          });
                                        }}
                                      />
                                      <span>{tpl.name}</span>
                                    </label>
                                  );
                                })}
                              </div>
                            </div>

                            <div className="settings-field">
                              <span>{s.aiRuleFolderLabel}</span>
                              <div className="settings-row">
                                <code className="export-folder-path">
                                  {activeRule.export_folder ||
                                    s.aiRuleFolderEmpty}
                                </code>
                                <button
                                  type="button"
                                  className="btn btn--ghost btn--compact"
                                  onClick={() => {
                                    void pickExportFolder().then((folder) => {
                                      if (folder) {
                                        patchActiveRule({
                                          export_folder: folder,
                                        });
                                      }
                                    });
                                  }}
                                >
                                  <span>{s.aiExportChooseBtn}</span>
                                </button>
                                {activeRule.export_folder && (
                                  <button
                                    type="button"
                                    className="btn btn--ghost btn--compact"
                                    onClick={() =>
                                      patchActiveRule({ export_folder: null })
                                    }
                                  >
                                    <span>{s.aiExportClearBtn}</span>
                                  </button>
                                )}
                              </div>
                            </div>

                            <label className="settings-toggle">
                              <span>
                                <strong>{s.aiRuleAutoExportLabel}</strong>
                                <small>{s.aiRuleAutoExportHint}</small>
                              </span>
                              <input
                                type="checkbox"
                                className="settings-switch"
                                checked={activeRule.auto_export}
                                onChange={(e) =>
                                  patchActiveRule({
                                    auto_export: e.target.checked,
                                  })
                                }
                              />
                            </label>
                          </div>
                        )}
                      </>
                    )}
                  </section>

                  <section className="settings-card">
                    <h3>{s.aiExportHeading}</h3>
                    <div className="settings-field">
                      <span>{s.aiExportFolderLabel}</span>
                      <div className="settings-row">
                        <code className="export-folder-path">
                          {draft.ai.export_folder || s.aiExportFolderEmpty}
                        </code>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          onClick={() => {
                            void pickExportFolder().then((folder) => {
                              if (folder) {
                                updateAi({ export_folder: folder });
                              }
                            });
                          }}
                        >
                          <span>{s.aiExportChooseBtn}</span>
                        </button>
                        {draft.ai.export_folder && (
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            onClick={() =>
                              updateAi({
                                export_folder: null,
                                auto_export_notes: false,
                              })
                            }
                          >
                            <span>{s.aiExportClearBtn}</span>
                          </button>
                        )}
                      </div>
                    </div>
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.aiAutoExportLabel}</strong>
                        <small>{s.aiAutoExportHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        disabled={!draft.ai.export_folder}
                        checked={Boolean(
                          draft.ai.auto_export_notes &&
                            draft.ai.export_folder,
                        )}
                        onChange={(e) =>
                          updateAi({ auto_export_notes: e.target.checked })
                        }
                      />
                    </label>
                  </section>
                </>
              );
            })()}

            {category === "assistant" && (
              <>
                {aiConfigAppliedNote && (
                  <p className="settings-ai-status is-ok">
                    {aiConfigAppliedNote}
                  </p>
                )}

                {aiConfigProposal && (
                  <section className="settings-card ai-config-proposal">
                    <div className="ai-config-proposal__head">
                      <strong>{s.aiConfigPreviewTitle}</strong>
                      <p className="ai-config-proposal__summary">
                        {aiConfigProposal.summary}
                      </p>
                    </div>
                    {aiConfigProposal.changes.length > 0 && (
                      <ul className="ai-config-proposal__list">
                        {aiConfigProposal.changes.map((c, idx) => (
                          <li key={idx}>{c}</li>
                        ))}
                      </ul>
                    )}
                    <div className="ai-setup-footer">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => setAiConfigProposal(null)}
                      >
                        <span>{s.aiConfigDiscardBtn}</span>
                      </button>
                      <button
                        type="button"
                        className="btn btn--primary btn--compact"
                        onClick={applyAiConfigProposal}
                      >
                        <IconCheck />
                        <span>{s.aiConfigApplyBtn}</span>
                      </button>
                    </div>
                  </section>
                )}

                <section className="settings-card">
                  <h3>{s.aiConfigTitle}</h3>
                  <p className="settings-note">{s.aiConfigDesc}</p>

                  {draft.ai.provider === "disabled" ? (
                    <div className="ai-setup-footer">
                      <span className="settings-note">
                        {s.aiConfigDisabledHint}
                      </span>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => setCategory("ai")}
                      >
                        <span>{s.aiConfigGoToAiBtn}</span>
                      </button>
                    </div>
                  ) : (
                    <>
                      <textarea
                        className="ai-config-assistant__input"
                        rows={3}
                        aria-label={s.aiConfigTitle}
                        placeholder={s.aiConfigPlaceholder}
                        value={aiConfigInput}
                        disabled={aiConfigBusy}
                        onChange={(e) => setAiConfigInput(e.target.value)}
                        onKeyDown={(e) => {
                          if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                            e.preventDefault();
                            void runAiConfigProposal();
                          }
                        }}
                      />
                      <div className="ai-setup-footer">
                        <AiModelPicker
                          ai={draft.ai}
                          appleIntelligenceAvailable={
                            view.engine.apple_intelligence_available
                          }
                          uiLanguage={draft.ui_language}
                          onSelectAi={(nextAi) =>
                            setDraft((prev) => ({ ...prev, ai: nextAi }))
                          }
                          onManageProviders={() => setCategory("ai")}
                        />
                        <button
                          type="button"
                          className="btn btn--primary btn--compact"
                          disabled={aiConfigBusy || aiConfigInput.trim() === ""}
                          onClick={() => void runAiConfigProposal()}
                        >
                          <IconSparkles />
                          <span>
                            {aiConfigBusy ? s.aiConfigRunning : s.aiConfigRunBtn}
                          </span>
                        </button>
                      </div>
                      {aiConfigError && (
                        <p className="settings-ai-status is-error">
                          {aiConfigError}
                        </p>
                      )}
                    </>
                  )}
                </section>

                <section className="settings-card">
                  <h3>{s.aiAgentHeading}</h3>
                  <p className="settings-note">{s.aiAgentDesc}</p>

                  <div className="settings-row">
                    <button
                      type="button"
                      className="btn btn--primary btn--compact"
                      onClick={() => void copyAgentPrompt()}
                    >
                      {agentPromptCopied ? <IconCheck /> : <IconCopy />}
                      <span>
                        {agentPromptCopied
                          ? s.aiAgentCopied
                          : s.aiAgentCopyBtn}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() => void copyMcpConfig()}
                    >
                      {mcpCopied ? <IconCheck /> : <IconCopy />}
                      <span>{mcpCopied ? s.mcpCopied : s.mcpCopyBtn}</span>
                    </button>
                  </div>

                  <div className="ai-agent-preview-links">
                    <button
                      type="button"
                      className="btn-link"
                      onClick={() => {
                        setAgentPromptVisible((v) => !v);
                        setMcpVisible(false);
                      }}
                    >
                      {agentPromptVisible
                        ? s.aiAgentHidePrompt
                        : s.aiAgentShowPrompt}
                    </button>
                    <button
                      type="button"
                      className="btn-link"
                      onClick={() => {
                        setMcpVisible((v) => !v);
                        setAgentPromptVisible(false);
                      }}
                    >
                      {mcpVisible ? s.aiAgentHideMcp : s.aiAgentShowMcp}
                    </button>
                  </div>

                  {agentPromptVisible && agentPrompt && (
                    <pre className="mcp-snippet-box ai-external-prompt-preview">
                      {agentPrompt}
                    </pre>
                  )}

                  {mcpVisible && mcpSnippet && (
                    <pre className="mcp-snippet-box">{mcpSnippet}</pre>
                  )}
                </section>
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
                                ...defaultScreen,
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
                                        ...defaultScreen,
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
                            {[1920, 2560, 3840].map((dim) => (
                              <button
                                key={dim}
                                type="button"
                                className={`btn btn--compact ${
                                  (draft.screen_capture?.max_dimension ?? 2560) === dim
                                    ? "btn--primary"
                                    : "btn--ghost"
                                }`}
                                onClick={() =>
                                  setDraft((prev) => ({
                                    ...prev,
                                    screen_capture: {
                                      ...defaultScreen,
                                      ...(prev.screen_capture ?? {}),
                                      max_dimension: dim,
                                    },
                                  }))
                                }
                              >
                                <span>
                                  {dim === 1920 ? "1080p" : dim === 2560 ? "1440p" : "4K"}
                                </span>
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
                            checked={
                              draft.screen_capture?.ocr_enabled ??
                              defaultScreen.ocr_enabled
                            }
                            onChange={(e) =>
                              setDraft((prev) => ({
                                ...prev,
                                screen_capture: {
                                  ...defaultScreen,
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
                                  ...defaultScreen,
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
                          value={diskBudgetText}
                          onChange={(e) => setDiskBudgetText(e.target.value)}
                          onBlur={(e) => {
                            const next = clampInt(e.target.value, 50, 10000, 500);
                            setDiskBudgetText(String(next));
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...defaultScreen,
                                ...(prev.screen_capture ?? {}),
                                disk_budget_mb: next,
                              },
                            }));
                          }}
                        />
                      </label>
                      <label className="settings-field">
                        <span>{s.screenRetentionLabel}</span>
                        <input
                          type="number"
                          min={1}
                          max={365}
                          value={retentionDaysText}
                          onChange={(e) => setRetentionDaysText(e.target.value)}
                          onBlur={(e) => {
                            const next = clampInt(e.target.value, 1, 365, 14);
                            setRetentionDaysText(String(next));
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...defaultScreen,
                                ...(prev.screen_capture ?? {}),
                                filmstrip_retention_days: next,
                              },
                            }));
                          }}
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
              const shortcutsCfg: ShortcutsSettings = {
                ...DEFAULT_SHORTCUTS_SETTINGS,
                ...(draft.shortcuts ?? {}),
              };
              const globalRows: Array<{
                field: keyof ShortcutsSettings;
                label: string;
                keys: readonly string[];
                requiresScreen?: boolean;
              }> = [
                {
                  field: "toggle_recording",
                  label: s.shortcutActions.recordToggle,
                  keys: formatShortcutKeys(shortcutsCfg.toggle_recording, isMac),
                },
                {
                  field: "quick_screenshot",
                  label: s.shortcutActions.quickSnap,
                  keys: formatShortcutKeys(shortcutsCfg.quick_screenshot, isMac),
                  requiresScreen: true,
                },
                {
                  field: "quick_annotate",
                  label: s.shortcutActions.quickAnnotate,
                  keys: formatShortcutKeys(shortcutsCfg.quick_annotate, isMac),
                  requiresScreen: true,
                },
                {
                  field: "toggle_screen_pause",
                  label: s.shortcutActions.pauseScreen,
                  keys: formatShortcutKeys(shortcutsCfg.toggle_screen_pause, isMac),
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

              const comboCounts = new Map<string, number>();
              for (const row of globalRows) {
                const norm = (shortcutsCfg[row.field] ?? "").trim().toLowerCase();
                if (!norm) continue;
                comboCounts.set(norm, (comboCounts.get(norm) ?? 0) + 1);
              }
              const duplicateCombo = Array.from(comboCounts.entries()).find(
                ([, count]) => count > 1,
              )?.[0];

              return (
                <>
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.shortcutsGlobalHeading}</h3>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => {
                          setRecordingShortcutKey(null);
                          setDraft((prev) => ({
                            ...prev,
                            shortcuts: { ...DEFAULT_SHORTCUTS_SETTINGS },
                          }));
                        }}
                      >
                        <span>{s.shortcutResetBtn}</span>
                      </button>
                    </div>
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
                      {globalRows.map((row) => {
                        const isRecordingThis = recordingShortcutKey === row.field;
                        const norm = (shortcutsCfg[row.field] ?? "")
                          .trim()
                          .toLowerCase();
                        const isDuplicate =
                          norm !== "" && (comboCounts.get(norm) ?? 0) > 1;
                        return (
                          <li
                            key={row.field}
                            className={`shortcut-row${isDuplicate ? " is-duplicate" : ""}`}
                          >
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
                            <button
                              type="button"
                              className={`shortcut-capture-btn${isRecordingThis ? " is-recording" : ""}`}
                              disabled={!globalEnabled}
                              aria-pressed={isRecordingThis}
                              aria-label={`${row.label}: ${row.keys.join(" + ")}`}
                              title={s.shortcutRecordPrompt}
                              onClick={() =>
                                setRecordingShortcutKey(
                                  isRecordingThis ? null : row.field,
                                )
                              }
                            >
                              {isRecordingThis ? (
                                <span className="shortcut-capture-btn__prompt">
                                  {s.shortcutRecordPrompt}
                                </span>
                              ) : (
                                <KeyCombo keys={row.keys} />
                              )}
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                    {duplicateCombo && (
                      <p className="settings-ai-status is-warn" role="alert">
                        {s.duplicateShortcutWarning(
                          formatShortcutKeys(duplicateCombo, isMac).join(" + "),
                        )}
                      </p>
                    )}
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
                  <div className="settings-toggle-list">
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.audioFeedbackLabel}</strong>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={draft.audio_feedback_enabled ?? true}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            audio_feedback_enabled: e.target.checked,
                          })
                        }
                      />
                    </label>

                    <label className="settings-toggle">
                      <span>
                        <strong>{s.autostartLabel}</strong>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={draft.autostart_enabled ?? false}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            autostart_enabled: e.target.checked,
                          })
                        }
                      />
                    </label>

                    <label className="settings-toggle">
                      <span>
                        <strong>{s.startHiddenLabel}</strong>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={draft.start_hidden ?? false}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            start_hidden: e.target.checked,
                          })
                        }
                      />
                    </label>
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

                    <label className="settings-toggle">
                      <span>
                        <strong>{s.whatsNewToggleLabel}</strong>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={draft.show_whats_new_on_update ?? true}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            show_whats_new_on_update: e.target.checked,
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
                  <div className="settings-field">
                    <span>{s.retentionLabel}</span>
                    <SelectMenu
                      ariaLabel={s.retentionLabel}
                      value={draft.retention_days ? String(draft.retention_days) : ""}
                      options={[
                        { value: "", label: s.retentionNever },
                        { value: "30", label: s.retentionDays(30) },
                        { value: "90", label: s.retentionDays(90) },
                        { value: "180", label: s.retentionDays(180) },
                      ]}
                      onChange={(val) =>
                        setDraft((prev) => ({
                          ...prev,
                          retention_days: val ? Number(val) : null,
                        }))
                      }
                    />
                  </div>
                </section>

                <section className="settings-card">
                  <h3>{s.hookHeading}</h3>
                  <label className="settings-toggle">
                    <span>
                      <strong>{s.hookEnabledLabel}</strong>
                    </span>
                    <input
                      type="checkbox"
                      className="settings-switch"
                      checked={draft.post_transcription_hook_enabled ?? false}
                      onChange={(e) =>
                        setDraft((prev) => ({
                          ...prev,
                          post_transcription_hook_enabled: e.target.checked,
                        }))
                      }
                    />
                  </label>
                  {draft.post_transcription_hook_enabled && (
                    <label className="settings-field">
                      <span>{s.hookPathLabel}</span>
                      <input
                        type="text"
                        placeholder={s.hookPathPlaceholder}
                        value={draft.post_transcription_hook_path ?? ""}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            post_transcription_hook_path: e.target.value.trim()
                              ? e.target.value
                              : null,
                          }))
                        }
                      />
                    </label>
                  )}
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

        {confirmDiscardOpen && (
          <div className="settings-unsaved-bar" role="alert">
            <span>{s.unsavedTitle}</span>
            <div className="settings-unsaved-bar__actions">
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => setConfirmDiscardOpen(false)}
              >
                {s.keepEditingBtn}
              </button>
              <button
                type="button"
                className="btn btn--danger btn--compact"
                onClick={() => {
                  setConfirmDiscardOpen(false);
                  onClose();
                }}
              >
                {s.discardBtn}
              </button>
              <button
                type="button"
                className="btn btn--primary btn--compact"
                onClick={() => void saveAndClose()}
              >
                {s.save}
              </button>
            </div>
          </div>
        )}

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
              onClick={requestClose}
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
            <div className="cleanup-dialog" ref={cleanupDialogRef}>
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
