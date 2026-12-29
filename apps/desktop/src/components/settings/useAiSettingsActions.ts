import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";

import {
  getAiConfigPrompt,
  getMcpConfigSnippet,
  probeLocalAiServers,
  proposeAiConfig,
  testAiConnection,
} from "../../api";
import { aiProfileKey, withSnapshottedProfile } from "../../aiProviders";
import type {
  AiConfigProposal,
  AiConnectionCheck,
  AiProviderProfile,
  AiSettings,
  AppSettings,
  DesktopViewState,
  LocalAiProbe,
} from "../../model";
import type { SettingsCategory } from "./types";

export interface UseAiSettingsActionsOptions {
  category: SettingsCategory;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  draftAiRef: MutableRefObject<AiSettings>;
  hasChangesRef: MutableRefObject<boolean>;
  rebaseBaselinePendingRef: MutableRefObject<boolean>;
  mountedRef: MutableRefObject<boolean>;
  llamaStatus: DesktopViewState["llama"];
  appliedNoteText: string;
  onUpdateAi: (patch: Partial<AiSettings>) => void;
  onApplyProposalSettings: (next: AppSettings) => void;
  onStartLlamaServer?: (modelPath: string) => Promise<boolean | void>;
}

export function useAiSettingsActions({
  category,
  draft,
  setDraft,
  draftAiRef,
  hasChangesRef,
  rebaseBaselinePendingRef,
  mountedRef,
  llamaStatus,
  appliedNoteText,
  onUpdateAi,
  onApplyProposalSettings,
  onStartLlamaServer,
}: UseAiSettingsActionsOptions) {
  const [aiCheck, setAiCheck] = useState<AiConnectionCheck | null>(null);
  const [testingAi, setTestingAi] = useState(false);
  const [startingLlama, setStartingLlama] = useState(false);
  const [showLocalApiKey, setShowLocalApiKey] = useState(
    () => draft.ai.api_key.trim() !== "",
  );
  const [customAiModelMode, setCustomAiModelMode] = useState(false);
  const [localProbes, setLocalProbes] = useState<LocalAiProbe[]>([]);
  const [autoPickedModel, setAutoPickedModel] = useState<string | null>(null);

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
  const aiTestSeqRef = useRef(0);
  const autoFetchTimerRef = useRef<number | null>(null);
  const probedLocalUrlsRef = useRef<Set<string>>(new Set());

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

  const resetEndpointState = useCallback(() => {
    aiTestSeqRef.current += 1;
    if (autoFetchTimerRef.current !== null) {
      window.clearTimeout(autoFetchTimerRef.current);
      autoFetchTimerRef.current = null;
    }
    setTestingAi(false);
    setAiCheck(null);
    setAutoPickedModel(null);
  }, []);

  const resetBeforeSelectProvider = useCallback(() => {
    setCustomAiModelMode(false);
    resetEndpointState();
  }, [resetEndpointState]);

  useEffect(() => {
    if (category !== "integrations") return;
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

  const runAiConfigProposal = async () => {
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
  };

  const copyAgentPrompt = async () => {
    try {
      const text = agentPrompt ?? (await getAiConfigPrompt(draft.ui_language));
      if (!mountedRef.current) return;
      setAgentPrompt(text);
      await navigator.clipboard?.writeText(text);
      if (!mountedRef.current) return;
      setAgentPromptCopied(true);
      if (agentCopyTimerRef.current !== null) {
        window.clearTimeout(agentCopyTimerRef.current);
      }
      agentCopyTimerRef.current = window.setTimeout(() => {
        agentCopyTimerRef.current = null;
        if (mountedRef.current) setAgentPromptCopied(false);
      }, 1800);
    } catch {
      // Clipboard write may fail in headless tests
    }
  };

  const applyAiConfigProposal = () => {
    if (!aiConfigProposal) return;
    onApplyProposalSettings(aiConfigProposal.next_settings);
    setAiConfigProposal(null);
    setAiConfigInput("");
    setAiConfigAppliedNote(appliedNoteText);
  };

  const copyMcpConfig = async () => {
    try {
      const text = mcpSnippet ?? (await getMcpConfigSnippet());
      if (!mountedRef.current) return;
      setMcpSnippet(text);
      await navigator.clipboard?.writeText(text);
      if (!mountedRef.current) return;
      setMcpCopied(true);
      if (mcpCopyTimerRef.current !== null) {
        window.clearTimeout(mcpCopyTimerRef.current);
      }
      mcpCopyTimerRef.current = window.setTimeout(() => {
        mcpCopyTimerRef.current = null;
        if (mountedRef.current) setMcpCopied(false);
      }, 1800);
    } catch {
      // Clipboard write may fail in headless tests
    }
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
      if (mountedRef.current && seq === aiTestSeqRef.current) {
        setAiCheck({
          ok: false,
          message: err instanceof Error ? err.message : String(err),
          models: [],
        });
        if (!background) {
          setDraft((prev) => ({
            ...prev,
            ai: {
              ...prev.ai,
              profiles: withSnapshottedProfile(prev.ai, undefined, false),
            },
          }));
        }
      }
    } finally {
      if (mountedRef.current && seq === aiTestSeqRef.current) {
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
  }, [category, draftAiRef, hasChangesRef, rebaseBaselinePendingRef, setDraft]);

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
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [category, draft.ai.provider, draft.ai.base_url, draft.ai.api_key]);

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
        onUpdateAi({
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

  return {
    aiCheck,
    setAiCheck,
    testingAi,
    setTestingAi,
    startingLlama,
    showLocalApiKey,
    setShowLocalApiKey,
    customAiModelMode,
    setCustomAiModelMode,
    localProbes,
    autoPickedModel,
    setAutoPickedModel,
    effectiveGgufPath,
    resetEndpointState,
    resetBeforeSelectProvider,
    runAiTest,
    handleStartLlama,
    aiConfigInput,
    setAiConfigInput,
    aiConfigBusy,
    aiConfigError,
    aiConfigProposal,
    setAiConfigProposal,
    aiConfigAppliedNote,
    agentPrompt,
    agentPromptVisible,
    setAgentPromptVisible,
    agentPromptCopied,
    mcpSnippet,
    mcpVisible,
    setMcpVisible,
    mcpCopied,
    runAiConfigProposal,
    copyAgentPrompt,
    applyAiConfigProposal,
    copyMcpConfig,
  };
}
