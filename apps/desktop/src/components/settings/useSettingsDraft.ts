import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MutableRefObject,
} from "react";

import {
  AI_PRESETS,
  aiProfileKey,
  recordRecentModel,
  withSnapshottedProfile,
} from "../../aiProviders";
import {
  ASR_MODELS,
  DEFAULT_EXCLUDED_APPS,
  DEFAULT_SHORTCUTS_SETTINGS,
  defaultAiTemplatesForLang,
  defaultModelForEngine,
  defaultScreenCaptureSettings,
  type AiConnectionCheck,
  type AiProvider,
  type AiSettings,
  type AppSettings,
  type AsrEngine,
  type DesktopViewState,
  type ScreenCaptureSettings,
  type ShortcutsSettings,
} from "../../model";
import {
  clampInt,
  eventToTauriShortcut,
  mergeExcludedApps,
  parseExcludedTokens,
  parseKeywords,
} from "./types";

export interface UseSettingsDraftOptions {
  view: DesktopViewState;
  requestCloseRef?: MutableRefObject<(() => void) | null>;
  cleanupOpen: boolean;
  deletingStorage: boolean;
  onCloseCleanup: () => void;
  onClose: () => void;
  onSaveSettings: (settings: AppSettings) => Promise<boolean | void>;
  onAiEndpointReset: () => void;
  onBeforeSelectProvider: () => void;
  aiCheckModels?: readonly string[];
}

export function useSettingsDraft({
  view,
  requestCloseRef,
  cleanupOpen,
  deletingStorage,
  onCloseCleanup,
  onClose,
  onSaveSettings,
  onAiEndpointReset,
  onBeforeSelectProvider,
  aiCheckModels,
}: UseSettingsDraftOptions) {
  const defaultScreen = defaultScreenCaptureSettings(view.engine.platform);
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
  const [recordingShortcutKey, setRecordingShortcutKey] = useState<
    keyof ShortcutsSettings | null
  >(null);
  const [selectedTemplateId, setSelectedTemplateId] = useState<string>(
    () =>
      (view.settings.ai.templates && view.settings.ai.templates[0]?.id) ??
      defaultAiTemplatesForLang(view.settings.ui_language)[0].id,
  );
  const [selectedRuleId, setSelectedRuleId] = useState<string | null>(
    () => view.settings.ai.project_rules?.[0]?.id ?? null,
  );

  const lastProviderKeyRef = useRef<Partial<Record<AiProvider, string>>>({});
  const draftAiRef = useRef(draft.ai);
  const rebaseBaselinePendingRef = useRef(false);
  const hasChangesRef = useRef(false);

  const currentSnapshot = useMemo(
    () =>
      JSON.stringify({
        draft,
        vocabText,
        excludedApps,
        excludedAppInput,
        diskBudgetText,
        retentionDaysText,
        ruleKeywordsText,
      }),
    [
      draft,
      vocabText,
      excludedApps,
      excludedAppInput,
      diskBudgetText,
      retentionDaysText,
      ruleKeywordsText,
    ],
  );

  const [baselineSnapshot, setBaselineSnapshot] = useState<string>(
    () => currentSnapshot,
  );

  useLayoutEffect(() => {
    if (rebaseBaselinePendingRef.current) {
      rebaseBaselinePendingRef.current = false;
      setBaselineSnapshot(currentSnapshot);
    }
  });

  const hasChanges = currentSnapshot !== baselineSnapshot;

  useEffect(() => {
    draftAiRef.current = draft.ai;
  }, [draft.ai]);

  useEffect(() => {
    hasChangesRef.current = hasChanges;
  }, [hasChanges]);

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

  const updateAi = (patch: Partial<AiSettings>) => {
    const endpointChanged =
      patch.provider !== undefined ||
      patch.base_url !== undefined ||
      patch.api_key !== undefined;
    if (endpointChanged) {
      onAiEndpointReset();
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
    onBeforeSelectProvider();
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
      custom_gguf_model_path: null,
      engine_models: {
        ...(prev.engine_models ?? {}),
        [currentEngine]: prev.model_id,
      },
    }));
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

  const applySettingsFromProposal = (next: AppSettings) => {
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
  };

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
          onCloseCleanup();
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
  }, [requestCloseRef, cleanupOpen, deletingStorage, onCloseCleanup, onClose]);

  const saveAndClose = async (latestAiCheck?: AiConnectionCheck | null) => {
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
      profiles: withSnapshottedProfile(draft.ai, latestAiCheck?.models ?? aiCheckModels),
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

  return {
    draft,
    setDraft,
    draftAiRef,
    hasChanges,
    hasChangesRef,
    rebaseBaselinePendingRef,
    vocabText,
    setVocabText,
    excludedApps,
    setExcludedApps,
    excludedAppInput,
    setExcludedAppInput,
    diskBudgetText,
    setDiskBudgetText,
    retentionDaysText,
    setRetentionDaysText,
    ruleKeywordsText,
    setRuleKeywordsText,
    confirmDiscardOpen,
    setConfirmDiscardOpen,
    recordingShortcutKey,
    setRecordingShortcutKey,
    selectedTemplateId,
    setSelectedTemplateId,
    selectedRuleId,
    setSelectedRuleId,
    updateAi,
    selectAiProvider,
    selectAsrEngine,
    addExcludedApps,
    removeExcludedApp,
    applySettingsFromProposal,
    requestClose,
    saveAndClose,
  };
}
