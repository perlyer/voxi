import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import { createPortal } from "react-dom";

import { askVoxi, testAiConnection } from "../api";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type AppSettings,
  type AskCitation,
  type AskHistoryTurn,
  type DesktopViewState,
} from "../model";
import {
  IconCheck,
  IconChevronRight,
  IconClose,
  IconPlay,
  IconRefresh,
  IconSend,
  IconSettings,
  IconSparkles,
} from "./icons";
import { aiProfileKey, findAiPreset, recordRecentModel } from "./SettingsModal";

export interface AskChatEntry {
  id: string;
  role: "user" | "assistant";
  content: string;
  citations?: AskCitation[];
  model?: string;
  failed?: boolean;
}

export interface AskViewProps {
  view: DesktopViewState;
  aiConfigured: boolean;
  initialScope?: "all" | "current";
  messages?: AskChatEntry[];
  onMessagesChange?: (
    updater: AskChatEntry[] | ((prev: AskChatEntry[]) => AskChatEntry[]),
  ) => void;
  onOpenSettings: () => void;
  onUpdateSettings: (settings: AppSettings) => Promise<boolean | void>;
  onOpenCitation: (conversationId: string, timestampMs: number) => void;
  onClose?: () => void;
}

export function AskView({
  view,
  aiConfigured,
  initialScope = "all",
  messages: controlledMessages,
  onMessagesChange,
  onOpenSettings,
  onUpdateSettings,
  onOpenCitation,
  onClose,
}: AskViewProps) {
  const lang = view.settings.ui_language;
  const s = getStrings(lang).ask;
  const selectedRec = view.recordings.find(
    (r) => r.conversation_id === view.selected_conversation_id,
  );

  const [scopeMode, setScopeMode] = useState<"all" | "current">(
    initialScope === "current" && selectedRec ? "current" : "all",
  );
  useEffect(() => {
    setScopeMode(initialScope === "current" && selectedRec ? "current" : "all");
  }, [initialScope, selectedRec?.conversation_id]);
  const [internalMessages, setInternalMessages] = useState<AskChatEntry[]>([]);
  const messages = controlledMessages ?? internalMessages;
  const setMessages = onMessagesChange ?? setInternalMessages;
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [modelMenuCoords, setModelMenuCoords] = useState<{
    bottom: number;
    left: number;
    width: number;
  } | null>(null);
  const [liveModels, setLiveModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);

  const scrollRef = useRef<HTMLDivElement>(null);
  const modelTriggerRef = useRef<HTMLButtonElement>(null);
  const modelMenuRef = useRef<HTMLDivElement>(null);
  const loadedProviderKeyRef = useRef<string | null>(null);
  const requestSeqRef = useRef(0);
  const aiSettingsRef = useRef(view.settings.ai);
  aiSettingsRef.current = view.settings.ai;

  const activePreset = useMemo(
    () => findAiPreset(view.settings.ai.provider, view.settings.ai.base_url),
    [view.settings.ai.provider, view.settings.ai.base_url],
  );

  const activeProfileKey = aiProfileKey(
    view.settings.ai.provider,
    view.settings.ai.base_url,
  );
  const cachedModels =
    view.settings.ai.profiles?.[activeProfileKey]?.cached_models ?? [];

  const candidateModels = useMemo(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    const pool = new Set<string>([
      ...liveModels,
      ...cachedModels,
      ...(activePreset?.recommendedModels ?? []),
    ]);
    const push = (raw: string | undefined) => {
      const val = raw?.trim() ?? "";
      if (!val || seen.has(val)) return;
      seen.add(val);
      list.push(val);
    };
    for (const m of view.settings.ai.recent_models ?? []) {
      if (pool.size === 0 || pool.has(m)) push(m);
    }
    for (const m of liveModels) push(m);
    for (const m of cachedModels) push(m);
    push(view.settings.ai.model);
    if (activePreset) {
      for (const m of activePreset.recommendedModels) push(m);
    }
    return list;
  }, [
    liveModels,
    cachedModels,
    view.settings.ai.recent_models,
    view.settings.ai.model,
    activePreset,
  ]);

  useEffect(() => {
    setLiveModels([]);
    loadedProviderKeyRef.current = null;
  }, [view.settings.ai.provider, view.settings.ai.base_url]);

  useEffect(() => {
    if (!modelMenuOpen) return;
    const updatePosition = () => {
      const el = modelTriggerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const viewportMax = Math.max(180, window.innerWidth - 16);
      const width = Math.min(viewportMax, Math.max(rect.width, 280));
      const left = Math.max(
        8,
        Math.min(rect.left, window.innerWidth - width - 8),
      );
      setModelMenuCoords({
        bottom: window.innerHeight - rect.top + 8,
        left,
        width,
      });
    };
    updatePosition();

    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        modelTriggerRef.current?.contains(target) ||
        modelMenuRef.current?.contains(target)
      ) {
        return;
      }
      setModelMenuOpen(false);
    };
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        setModelMenuOpen(false);
        modelTriggerRef.current?.focus();
      }
    };

    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", updatePosition);

    let cancelled = false;
    let finished = false;
    const key = `${view.settings.ai.provider}:${view.settings.ai.base_url}:${view.settings.ai.api_key ? "1" : "0"}`;
    if (aiConfigured && loadedProviderKeyRef.current !== key) {
      loadedProviderKeyRef.current = key;
      setLoadingModels(true);
      void testAiConnection(aiSettingsRef.current)
        .then((res) => {
          if (!cancelled && res.ok && res.models.length > 0) {
            setLiveModels(res.models);
          }
        })
        .catch(() => {})
        .finally(() => {
          finished = true;
          setLoadingModels(false);
        });
    }

    return () => {
      cancelled = true;
      if (!finished) {
        loadedProviderKeyRef.current = null;
        setLoadingModels(false);
      }
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", updatePosition);
    };
  }, [
    modelMenuOpen,
    aiConfigured,
    view.settings.ai.provider,
    view.settings.ai.base_url,
    view.settings.ai.api_key,
  ]);

  useEffect(() => {
    if (scopeMode === "current" && !selectedRec) {
      setScopeMode("all");
    }
  }, [scopeMode, selectedRec]);

  useEffect(() => {
    if (scrollRef.current) {
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    }
  }, [messages, loading]);

  const sendQuestion = async (rawText: string) => {
    const question = rawText.trim();
    if (!question || loading) return;

    const reqSeq = ++requestSeqRef.current;
    const history: AskHistoryTurn[] = messages
      .filter((m) => !m.failed)
      .map((m) => ({
        role: m.role,
        content: m.content,
      }));
    const userMsg: AskChatEntry = {
      id: `u-${Date.now()}-${Math.random()}`,
      role: "user",
      content: question,
    };

    setMessages((prev) => [...prev, userMsg]);
    setDraft("");
    setError(null);
    setLoading(true);

    try {
      const scopeId =
        scopeMode === "current" && selectedRec
          ? selectedRec.conversation_id
          : null;
      const reply = await askVoxi(question, scopeId, history);
      if (reqSeq !== requestSeqRef.current) return;
      setMessages((prev) => [
        ...prev,
        {
          id: `a-${Date.now()}-${Math.random()}`,
          role: "assistant",
          content: reply.answer,
          citations: reply.citations,
          model: reply.model,
        },
      ]);
    } catch (err) {
      if (reqSeq !== requestSeqRef.current) return;
      setMessages((prev) =>
        prev.map((m) => (m.id === userMsg.id ? { ...m, failed: true } : m)),
      );
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (reqSeq === requestSeqRef.current) {
        setLoading(false);
      }
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void sendQuestion(draft);
    }
  };

  return (
    <section className="screen ask-view" aria-label={s.screenLabel}>
      <header className="ask-view__head">
        <div>
          <h1 className="ask-view__title">{s.title}</h1>
          <p className="ask-view__subtitle">{s.subtitle}</p>
        </div>

        <div className="ask-view__controls">
          <div className="ask-scope-group" role="group" aria-label={s.title}>
            <button
              type="button"
              aria-pressed={scopeMode === "all"}
              className={`pill-btn pill-btn--sm${scopeMode === "all" ? " is-active" : ""}`}
              onClick={() => setScopeMode("all")}
            >
              {s.scopeAll(view.recordings.length)}
            </button>
            {selectedRec && (
              <button
                type="button"
                aria-pressed={scopeMode === "current"}
                className={`pill-btn pill-btn--sm${
                  scopeMode === "current" ? " is-active" : ""
                }`}
                onClick={() => setScopeMode("current")}
              >
                {s.scopeCurrent(selectedRec.title)}
              </button>
            )}
          </div>

          {messages.length > 0 && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => {
                requestSeqRef.current += 1;
                setLoading(false);
                setMessages([]);
                setError(null);
              }}
            >
              <IconRefresh />
              <span>{s.newChat}</span>
            </button>
          )}
          {onClose && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              aria-label={s.close}
              title={s.close}
              onClick={onClose}
            >
              <IconClose />
            </button>
          )}
        </div>
      </header>

      {!aiConfigured && (
        <div className="ask-setup-banner" role="status">
          <p>{s.setupAiPrompt}</p>
          <button
            type="button"
            className="btn btn--primary btn--compact"
            onClick={onOpenSettings}
          >
            <IconSparkles />
            <span>{s.setupAiBtn}</span>
          </button>
        </div>
      )}

      <div ref={scrollRef} className="ask-messages">
        {messages.length === 0 ? (
          <div className="ask-empty">
            <p className="ask-empty__title">{s.emptyTitle}</p>
            <div className="ask-suggestions">
              {s.emptySuggestions.map((prompt) => (
                <button
                  key={prompt}
                  type="button"
                  className="ask-suggestion-chip"
                  disabled={!aiConfigured || loading || view.recordings.length === 0}
                  onClick={() => void sendQuestion(prompt)}
                >
                  {prompt}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((msg) => (
            <article
              key={msg.id}
              className={`ask-msg ask-msg--${msg.role}`}
            >
              <p className="ask-msg__text">{msg.content}</p>
              {msg.citations && msg.citations.length > 0 && (
                <div className="ask-citations">
                  <span className="ask-citations__label">
                    {s.citationsHeading}
                  </span>
                  <div className="ask-citations__list">
                    {msg.citations.map((cit, idx) => (
                      <button
                        key={`${cit.conversation_id}-${cit.timestamp_ms}-${idx}`}
                        type="button"
                        className="ask-citation-btn"
                        onClick={() =>
                          onOpenCitation(cit.conversation_id, cit.timestamp_ms)
                        }
                      >
                        <span className="ask-citation-btn__top">
                          <IconPlay />
                          <strong>{cit.title}</strong>
                          <code>{formatMmSs(cit.timestamp_ms)}</code>
                        </span>
                        {cit.quote && (
                          <span className="ask-citation-btn__quote">
                            {cit.quote}
                          </span>
                        )}
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </article>
          ))
        )}

        {loading && (
          <div className="ask-thinking" role="status">
            <span className="status-dot status-dot--live" aria-hidden="true" />
            <span>{s.thinking}</span>
          </div>
        )}

        {error && (
          <div className="ask-error" role="alert">
            {error}
          </div>
        )}
      </div>

      <form
        className="ask-composer"
        onSubmit={(e) => {
          e.preventDefault();
          void sendQuestion(draft);
        }}
      >
        <textarea
          rows={2}
          className="ask-composer__input"
          placeholder={s.placeholder}
          value={draft}
          disabled={!aiConfigured || loading || view.recordings.length === 0}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={handleKeyDown}
        />
        <div className="ask-composer__bar">
          <button
            ref={modelTriggerRef}
            type="button"
            className={`ask-composer__model${modelMenuOpen ? " is-open" : ""}`}
            aria-haspopup="menu"
            aria-expanded={modelMenuOpen}
            aria-label={s.modelMenuLabel}
            onClick={() => setModelMenuOpen((open) => !open)}
          >
            <span className="ask-composer__model-icon" aria-hidden="true">
              {activePreset?.icon ?? <IconSparkles />}
            </span>
            <span>
              {aiConfigured && view.settings.ai.model
                ? view.settings.ai.model
                : s.setupAiBtn}
            </span>
            <IconChevronRight />
          </button>

          {modelMenuOpen &&
            modelMenuCoords &&
            createPortal(
              <div
                ref={modelMenuRef}
                className="quick-menu"
                role="menu"
                aria-label={s.modelMenuLabel}
                style={
                  {
                    "--quick-menu-bottom": `${modelMenuCoords.bottom}px`,
                    "--quick-menu-left": `${modelMenuCoords.left}px`,
                    "--quick-menu-width": `${modelMenuCoords.width}px`,
                  } as CSSProperties
                }
              >
                <div className="quick-menu__header">
                  {activePreset?.icon && (
                    <span className="quick-menu__header-icon" aria-hidden="true">
                      {activePreset.icon}
                    </span>
                  )}
                  <span>
                    {aiConfigured
                      ? (activePreset?.label ?? view.settings.ai.provider)
                      : s.modelMenuLabel}
                  </span>
                  {loadingModels && (
                    <span className="quick-menu__status">
                      {s.modelMenuLoading}
                    </span>
                  )}
                </div>

                {!aiConfigured ? (
                  <div className="quick-menu__empty">
                    {s.modelMenuUnconfigured}
                  </div>
                ) : (
                  <div className="quick-menu__list">
                    {candidateModels.map((model) => {
                      const active = model === view.settings.ai.model;
                      return (
                        <button
                          key={model}
                          type="button"
                          role="menuitemradio"
                          aria-checked={active}
                          className={`quick-menu__item${active ? " is-selected" : ""}`}
                          title={model}
                          onClick={() => {
                            setModelMenuOpen(false);
                            const nextProfiles = {
                              ...(view.settings.ai.profiles ?? {}),
                              [activeProfileKey]: {
                                base_url: view.settings.ai.base_url,
                                model,
                                api_key: view.settings.ai.api_key,
                                cached_models: Array.from(
                                  new Set([...liveModels, ...cachedModels]),
                                ),
                              },
                            };
                            void onUpdateSettings({
                              ...view.settings,
                              ai: {
                                ...view.settings.ai,
                                model,
                                profiles: nextProfiles,
                                recent_models: recordRecentModel(
                                  view.settings.ai.recent_models,
                                  model,
                                ),
                              },
                            });
                          }}
                        >
                          <span className="quick-menu__item-label quick-menu__item-label--mono">
                            {model}
                          </span>
                          {active && (
                            <span
                              className="quick-menu__check"
                              aria-hidden="true"
                            >
                              <IconCheck />
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </div>
                )}

                <div className="quick-menu__divider" />
                <button
                  type="button"
                  role="menuitem"
                  className="quick-menu__action"
                  onClick={() => {
                    setModelMenuOpen(false);
                    onOpenSettings();
                  }}
                >
                  <IconSettings />
                  <span>{s.modelOpenSettings}</span>
                </button>
              </div>,
              document.body,
            )}

          <button
            type="submit"
            className="ask-composer__send"
            disabled={
              !aiConfigured ||
              loading ||
              view.recordings.length === 0 ||
              draft.trim().length === 0
            }
            aria-label={s.send}
            title={s.send}
          >
            <IconSend />
          </button>
        </div>
      </form>
    </section>
  );
}
