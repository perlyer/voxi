import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";

import {
  askVoxi,
  cancelAsk,
  deleteAskSession,
  getAskSession,
  listAskSessions,
  subscribeAskChunk,
} from "../api";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type AppSettings,
  type AskCitation,
  type AskHistoryTurn,
  type AskScope,
  type AskSessionSummary,
  type DesktopViewState,
} from "../model";
import { AiModelPicker } from "./AiModelPicker";
import { MarkdownView } from "./MarkdownView";
import {
  IconClose,
  IconPlay,
  IconRefresh,
  IconSend,
  IconSparkles,
  IconStop,
  IconTrash,
} from "./icons";

export interface AskChatEntry {
  id: string;
  role: "user" | "assistant";
  content: string;
  citations?: AskCitation[];
  model?: string;
  failed?: boolean;
  streaming?: boolean;
}

type PeriodPreset = "all" | "7d" | "30d" | "90d" | "custom";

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

function dateInputToMs(raw: string, endOfDay: boolean): number | null {
  if (!raw.trim()) return null;
  const suffix = endOfDay ? "T23:59:59.999" : "T00:00:00.000";
  const parsed = Date.parse(`${raw.trim()}${suffix}`);
  return Number.isFinite(parsed) ? parsed : null;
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

  const [scopeMode, setScopeMode] = useState<
    "all" | "current" | "project" | "selected"
  >(initialScope === "current" && selectedRec ? "current" : "all");
  const [selectedProject, setSelectedProject] = useState<string>("");
  const [pickedIds, setPickedIds] = useState<string[]>([]);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [pickerQuery, setPickerQuery] = useState("");
  const [period, setPeriod] = useState<PeriodPreset>("all");
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");

  const [historyOpen, setHistoryOpen] = useState(false);
  const [sessions, setSessions] = useState<AskSessionSummary[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [armedDeleteSessionId, setArmedDeleteSessionId] = useState<string | null>(null);

  const [internalMessages, setInternalMessages] = useState<AskChatEntry[]>([]);
  const messages = controlledMessages ?? internalMessages;
  const setMessages = onMessagesChange ?? setInternalMessages;
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const scrollRef = useRef<HTMLDivElement>(null);
  const requestSeqRef = useRef(0);
  const sessionLoadSeqRef = useRef(0);
  const deleteArmTimerRef = useRef<number | null>(null);
  const activeRequestIdRef = useRef<string | null>(null);
  const streamingMsgIdRef = useRef<string | null>(null);
  const dateFormatter = useMemo(
    () =>
      new Intl.DateTimeFormat(lang === "en" ? "en-US" : "ru-RU", {
        year: "numeric",
        month: "short",
        day: "numeric",
      }),
    [lang],
  );
  const formatShortDate = (ms: number) => dateFormatter.format(new Date(ms));

  useEffect(() => {
    return () => {
      if (deleteArmTimerRef.current !== null) {
        window.clearTimeout(deleteArmTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!historyOpen) {
      setArmedDeleteSessionId(null);
    }
  }, [historyOpen]);

  const projectOptions = useMemo(() => {
    const out: Array<{ value: string; label: string }> = [];
    const seen = new Set<string>();
    for (const rule of view.settings.ai.project_rules ?? []) {
      if (!seen.has(rule.id)) {
        seen.add(rule.id);
        out.push({ value: rule.id, label: rule.name });
      }
    }
    for (const rec of view.recordings) {
      const pid = rec.project_id?.trim();
      if (pid && !seen.has(pid)) {
        seen.add(pid);
        out.push({ value: pid, label: pid });
      }
    }
    return out;
  }, [view.settings.ai.project_rules, view.recordings]);

  const refreshSessions = useCallback(() => {
    void listAskSessions()
      .then((list) => setSessions(list))
      .catch(() => {});
  }, []);

  useEffect(() => {
    refreshSessions();
  }, [refreshSessions]);

  useEffect(() => {
    if (initialScope === "current" && selectedRec) {
      setScopeMode("current");
    } else if (initialScope === "all") {
      setScopeMode((cur) => (cur === "project" || cur === "selected" ? cur : "all"));
    }
  }, [initialScope, selectedRec?.conversation_id]);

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

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void subscribeAskChunk((payload) => {
      if (!active) return;
      if (
        !activeRequestIdRef.current ||
        payload.request_id !== activeRequestIdRef.current
      ) {
        return;
      }
      if (payload.done || !payload.delta) return;
      const targetId = streamingMsgIdRef.current;
      if (!targetId) return;
      setMessages((prev) =>
        prev.map((m) =>
          m.id === targetId
            ? { ...m, content: `${m.content}${payload.delta}`, streaming: true }
            : m,
        ),
      );
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});
    return () => {
      active = false;
      requestSeqRef.current += 1;
      unlisten?.();
      const hadActiveStream =
        activeRequestIdRef.current !== null || streamingMsgIdRef.current !== null;
      const sid = streamingMsgIdRef.current;
      activeRequestIdRef.current = null;
      streamingMsgIdRef.current = null;
      if (hadActiveStream) {
        void cancelAsk();
        if (sid) {
          setMessages((prev) =>
            prev.flatMap((m) => {
              if (m.id !== sid) return [m];
              if (m.content.trim() === "") return [];
              return [{ ...m, streaming: false }];
            }),
          );
        }
      }
    };
  }, [setMessages]);

  const buildScope = (): AskScope => {
    const now = Date.now();
    let date_from_ms: number | null = null;
    let date_to_ms: number | null = null;
    if (period === "7d") {
      date_from_ms = now - 7 * 86_400_000;
    } else if (period === "30d") {
      date_from_ms = now - 30 * 86_400_000;
    } else if (period === "90d") {
      date_from_ms = now - 90 * 86_400_000;
    } else if (period === "custom") {
      date_from_ms = dateInputToMs(customFrom, false);
      date_to_ms = dateInputToMs(customTo, true);
    }

    if (scopeMode === "current" && selectedRec) {
      return {
        mode: "current",
        conversation_id: selectedRec.conversation_id,
      };
    }
    if (scopeMode === "project" && selectedProject) {
      return {
        mode: "project",
        project: selectedProject,
        date_from_ms,
        date_to_ms,
      };
    }
    if (scopeMode === "selected" && pickedIds.length > 0) {
      return {
        mode: "selected",
        conversation_ids: pickedIds,
      };
    }
    return {
      mode: "all",
      date_from_ms,
      date_to_ms,
    };
  };

  const handleStopStreaming = () => {
    requestSeqRef.current += 1;
    activeRequestIdRef.current = null;
    const sid = streamingMsgIdRef.current;
    streamingMsgIdRef.current = null;
    setLoading(false);
    void cancelAsk();
    if (sid) {
      setMessages((prev) =>
        prev.flatMap((m) => {
          if (m.id !== sid) return [m];
          if (m.content.trim() === "") return [];
          return [{ ...m, streaming: false }];
        }),
      );
    }
  };

  const sendQuestion = async (rawText: string, replaceFailedId?: string) => {
    const question = rawText.trim();
    if (!question || loading) return;

    const reqSeq = ++requestSeqRef.current;
    const requestId = `ask-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    const assistantMsgId = `a-${Date.now()}-${Math.random()}`;
    activeRequestIdRef.current = requestId;
    streamingMsgIdRef.current = assistantMsgId;

    const history: AskHistoryTurn[] = messages
      .filter((m) => !m.failed && m.id !== replaceFailedId)
      .map((m) => ({
        role: m.role,
        content: m.content,
      }));
    const userMsg: AskChatEntry = {
      id: `u-${Date.now()}-${Math.random()}`,
      role: "user",
      content: question,
    };

    setMessages((prev) => [
      ...(replaceFailedId ? prev.filter((m) => m.id !== replaceFailedId) : prev),
      userMsg,
      {
        id: assistantMsgId,
        role: "assistant",
        content: "",
        streaming: true,
      },
    ]);
    setDraft("");
    setError(null);
    setLoading(true);
    setPickerOpen(false);

    try {
      const builtScope = buildScope();
      const scopeConvId =
        builtScope.mode === "current" ? builtScope.conversation_id ?? null : null;
      const reply = await askVoxi(question, scopeConvId, history, {
        scope: builtScope,
        sessionId: activeSessionId,
        requestId,
      });
      if (reqSeq !== requestSeqRef.current) return;
      activeRequestIdRef.current = null;
      streamingMsgIdRef.current = null;
      if (reply.session_id) {
        setActiveSessionId(reply.session_id);
        refreshSessions();
      }
      setMessages((prev) =>
        prev.map((m) =>
          m.id === assistantMsgId
            ? {
                ...m,
                content: reply.answer,
                citations: reply.citations,
                model: reply.model,
                streaming: false,
              }
            : m,
        ),
      );
    } catch (err) {
      if (reqSeq !== requestSeqRef.current) return;
      activeRequestIdRef.current = null;
      streamingMsgIdRef.current = null;
      const errMsg = err instanceof Error ? err.message : String(err);
      setMessages((prev) =>
        prev
          .filter((m) => m.id !== assistantMsgId)
          .map((m) => (m.id === userMsg.id ? { ...m, failed: true } : m)),
      );
      if (errMsg !== "AI_ANALYSIS_CANCELED") {
        setError(errMsg);
      }
    } finally {
      if (reqSeq === requestSeqRef.current) {
        setLoading(false);
      }
    }
  };

  const handleLoadSession = async (sessionId: string) => {
    handleStopStreaming();
    const seq = ++sessionLoadSeqRef.current;
    try {
      const detail = await getAskSession(sessionId);
      if (seq !== sessionLoadSeqRef.current) return;
      setActiveSessionId(detail.session.id);
      setMessages(
        detail.messages.map((m) => ({
          id: m.id,
          role: m.role === "assistant" ? "assistant" : "user",
          content: m.content,
          citations: m.citations,
          model: m.model ?? undefined,
        })),
      );
      if (detail.session.scope.mode === "project" && detail.session.scope.project) {
        setScopeMode("project");
        setSelectedProject(detail.session.scope.project);
      } else if (
        detail.session.scope.mode === "selected" &&
        detail.session.scope.conversation_ids
      ) {
        setScopeMode("selected");
        setPickedIds(detail.session.scope.conversation_ids);
      }
      setHistoryOpen(false);
      setError(null);
    } catch (err) {
      if (seq !== sessionLoadSeqRef.current) return;
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteSession = async (sessionId: string) => {
    if (armedDeleteSessionId !== sessionId) {
      setArmedDeleteSessionId(sessionId);
      if (deleteArmTimerRef.current !== null) {
        window.clearTimeout(deleteArmTimerRef.current);
      }
      deleteArmTimerRef.current = window.setTimeout(() => {
        deleteArmTimerRef.current = null;
        setArmedDeleteSessionId((cur) => (cur === sessionId ? null : cur));
      }, 3_000);
      return;
    }
    setArmedDeleteSessionId(null);
    try {
      await deleteAskSession(sessionId);
      if (activeSessionId === sessionId) {
        setActiveSessionId(null);
        setMessages([]);
      }
      refreshSessions();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void sendQuestion(draft);
    }
  };

  const togglePickedCall = (id: string) => {
    setPickedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleNewChat = () => {
    handleStopStreaming();
    setActiveSessionId(null);
    setMessages([]);
    setError(null);
  };

  return (
    <section className="screen ask-view" aria-label={s.screenLabel}>
      <header className="ask-view__head">
        <div>
          <h1 className="ask-view__title">{s.title}</h1>
          <p className="ask-view__subtitle">{s.subtitle}</p>
        </div>

        <div className="ask-view__controls">
          <button
            type="button"
            className={`btn btn--ghost btn--compact${historyOpen ? " is-active" : ""}`}
            aria-pressed={historyOpen}
            onClick={() => {
              if (!historyOpen) refreshSessions();
              setHistoryOpen((v) => !v);
            }}
          >
            <span>
              {s.historyToggle}
              {sessions.length > 0 ? ` (${sessions.length})` : ""}
            </span>
          </button>

          {messages.length > 0 && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={handleNewChat}
            >
              <IconRefresh />
              <span>{s.newChat}</span>
            </button>
          )}
          {onClose && (
            <button
              type="button"
              className="modal-close-btn"
              aria-label={s.close}
              title={s.close}
              onClick={onClose}
            >
              <IconClose />
            </button>
          )}
        </div>
      </header>

      <div className="ask-scope-toolbar">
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
              title={selectedRec.title}
              className={`pill-btn pill-btn--sm${scopeMode === "current" ? " is-active" : ""}`}
              onClick={() => setScopeMode("current")}
            >
              <span className="pill-btn__label">
                {s.scopeCurrent(selectedRec.title)}
              </span>
            </button>
          )}
          <button
            type="button"
            aria-pressed={scopeMode === "project"}
            className={`pill-btn pill-btn--sm${scopeMode === "project" ? " is-active" : ""}`}
            onClick={() => {
              setScopeMode("project");
              if (!selectedProject && projectOptions[0]) {
                setSelectedProject(projectOptions[0].value);
              }
            }}
          >
            {s.scopeProject}
          </button>
          <button
            type="button"
            aria-pressed={scopeMode === "selected"}
            className={`pill-btn pill-btn--sm${scopeMode === "selected" ? " is-active" : ""}`}
            onClick={() => {
              setScopeMode("selected");
              setPickerOpen((v) => !v);
            }}
          >
            {s.scopeSelected(pickedIds.length)}
          </button>
        </div>

        {scopeMode === "project" && (
          <select
            className="ask-scope-select"
            aria-label={s.scopeProject}
            value={selectedProject}
            onChange={(e) => setSelectedProject(e.currentTarget.value)}
          >
            <option value="">{s.scopeProjectPlaceholder}</option>
            <option value="__none__">{s.scopeNoProject}</option>
            {projectOptions.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        )}

        {(scopeMode === "all" || scopeMode === "project") && (
          <div className="ask-period-group" role="group" aria-label={s.periodGroupLabel}>
            {(
              [
                ["all", s.periodAll],
                ["7d", s.period7d],
                ["30d", s.period30d],
                ["90d", s.period90d],
                ["custom", s.periodCustom],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={period === key}
                className={`pill-btn pill-btn--sm${period === key ? " is-active" : ""}`}
                onClick={() => setPeriod(key)}
              >
                {label}
              </button>
            ))}
          </div>
        )}

        {period === "custom" && (scopeMode === "all" || scopeMode === "project") && (
          <div className="ask-date-range">
            <input
              type="date"
              className="ask-date-input"
              aria-label={s.dateFromLabel}
              value={customFrom}
              onChange={(e) => setCustomFrom(e.currentTarget.value)}
            />
            <span>–</span>
            <input
              type="date"
              className="ask-date-input"
              aria-label={s.dateToLabel}
              value={customTo}
              onChange={(e) => setCustomTo(e.currentTarget.value)}
            />
          </div>
        )}
      </div>

      {scopeMode === "selected" && pickerOpen && (() => {
        const pq = pickerQuery.trim().toLowerCase();
        const filteredCalls = pq
          ? view.recordings.filter((rec) => rec.title.toLowerCase().includes(pq))
          : view.recordings;
        return (
          <div className="ask-call-picker" role="region" aria-label={s.scopePickCalls}>
            <div className="ask-call-picker__bar">
              <input
                type="search"
                className="ask-call-picker__search"
                aria-label={s.pickerSearchPlaceholder}
                placeholder={s.pickerSearchPlaceholder}
                value={pickerQuery}
                onChange={(e) => setPickerQuery(e.currentTarget.value)}
              />
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => setPickerOpen(false)}
              >
                <span>{s.pickerClose}</span>
              </button>
            </div>
            {filteredCalls.length === 0 ? (
              <p className="ask-history-panel__empty">{s.pickerEmpty}</p>
            ) : (
              <div className="ask-call-picker__list">
                {filteredCalls.map((rec) => {
                  const checked = pickedIds.includes(rec.conversation_id);
                  return (
                    <label key={rec.conversation_id} className="ask-call-picker__item">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => togglePickedCall(rec.conversation_id)}
                      />
                      <span>{rec.title}</span>
                      <small>{formatShortDate(rec.created_at_ms)}</small>
                    </label>
                  );
                })}
              </div>
            )}
          </div>
        );
      })()}

      {historyOpen && (
        <div className="ask-history-panel" role="region" aria-label={s.historyToggle}>
          {sessions.length === 0 ? (
            <p className="ask-history-panel__empty">{s.historyEmpty}</p>
          ) : (
            <ul className="ask-history-panel__list">
              {sessions.map((sess) => {
                const armed = armedDeleteSessionId === sess.id;
                return (
                  <li
                    key={sess.id}
                    className={`ask-history-item${sess.id === activeSessionId ? " is-active" : ""}`}
                  >
                    <button
                      type="button"
                      className="ask-history-item__btn"
                      onClick={() => void handleLoadSession(sess.id)}
                    >
                      <span>{sess.title}</span>
                      <small>{formatShortDate(sess.updated_at_ms)}</small>
                    </button>
                    <button
                      type="button"
                      className={`ask-history-item__del${armed ? " btn--danger-inline" : ""}`}
                      aria-label={armed ? s.deleteSessionConfirm : s.deleteSession}
                      title={armed ? s.deleteSessionConfirm : s.deleteSession}
                      onClick={() => void handleDeleteSession(sess.id)}
                    >
                      {armed ? <span>{s.deleteSessionConfirm}</span> : <IconTrash />}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}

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
          messages.map((msg) => {
            if (msg.role === "assistant" && msg.streaming && !msg.content) {
              return (
                <div key={msg.id} className="ask-thinking" role="status">
                  <span className="status-dot status-dot--live" aria-hidden="true" />
                  <span>{s.thinking}</span>
                </div>
              );
            }
            return (
              <article
                key={msg.id}
                className={`ask-msg ask-msg--${msg.role}${msg.failed ? " is-failed" : ""}`}
              >
                {msg.role === "assistant" ? (
                  <MarkdownView
                    markdown={msg.content}
                    onJumpTimestamp={
                      msg.citations && msg.citations.length > 0
                        ? (ms) => {
                            const cits = msg.citations!;
                            let best = cits[0];
                            let bestDiff = Math.abs(cits[0].timestamp_ms - ms);
                            for (let i = 1; i < cits.length; i += 1) {
                              const diff = Math.abs(cits[i].timestamp_ms - ms);
                              if (diff < bestDiff) {
                                bestDiff = diff;
                                best = cits[i];
                              }
                            }
                            onOpenCitation(best.conversation_id, ms);
                          }
                        : undefined
                    }
                  />
                ) : (
                  <p className="ask-msg__text">{msg.content}</p>
                )}
                {msg.failed && (
                  <div className="ask-msg__failed-row">
                    <span className="ask-msg__failed-badge">
                      {s.failedBadge}
                    </span>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      disabled={loading || !aiConfigured}
                      onClick={() => void sendQuestion(msg.content, msg.id)}
                    >
                      <IconRefresh />
                      <span>{s.retryBtn}</span>
                    </button>
                  </div>
                )}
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
                            {cit.date && <span className="ask-citation-btn__date">{cit.date}</span>}
                            {cit.source === "screen" && (
                              <span className="ask-citation-btn__badge">{s.sourceScreen}</span>
                            )}
                            {cit.source === "notes" && (
                              <span className="ask-citation-btn__badge">{s.sourceNotes}</span>
                            )}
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
            );
          })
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
          aria-label={s.placeholder}
          placeholder={s.placeholder}
          value={draft}
          disabled={!aiConfigured || loading || view.recordings.length === 0}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={handleKeyDown}
        />
        <div className="ask-composer__bar">
          {aiConfigured ? (
            <AiModelPicker
              ai={view.settings.ai}
              appleIntelligenceAvailable={view.engine.apple_intelligence_available}
              uiLanguage={lang}
              ariaLabel={s.modelMenuLabel}
              openUpward
              onSelectAi={(nextAi) =>
                void onUpdateSettings({
                  ...view.settings,
                  ai: nextAi,
                })
              }
              onManageProviders={onOpenSettings}
            />
          ) : (
            <button
              type="button"
              className="ask-composer__model"
              onClick={onOpenSettings}
            >
              <span className="ask-composer__model-icon" aria-hidden="true">
                <IconSparkles />
              </span>
              <span>{s.setupAiBtn}</span>
            </button>
          )}

          {loading ? (
            <button
              type="button"
              className="ask-composer__send ask-composer__stop"
              aria-label={s.stopBtn}
              title={s.stopBtn}
              onClick={handleStopStreaming}
            >
              <IconStop />
            </button>
          ) : (
            <button
              type="submit"
              className="ask-composer__send"
              disabled={
                !aiConfigured ||
                view.recordings.length === 0 ||
                draft.trim().length === 0
              }
              aria-label={s.send}
              title={s.send}
            >
              <IconSend />
            </button>
          )}
        </div>
      </form>
    </section>
  );
}
