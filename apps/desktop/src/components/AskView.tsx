import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";

import { askVoxi } from "../api";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type AppSettings,
  type AskCitation,
  type AskHistoryTurn,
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
} from "./icons";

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
  const [internalMessages, setInternalMessages] = useState<AskChatEntry[]>([]);
  const messages = controlledMessages ?? internalMessages;
  const setMessages = onMessagesChange ?? setInternalMessages;
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const scrollRef = useRef<HTMLDivElement>(null);
  const requestSeqRef = useRef(0);
  const scopeKeyRef = useRef<string | null>(null);

  useEffect(() => {
    setScopeMode(initialScope === "current" && selectedRec ? "current" : "all");
  }, [initialScope, selectedRec?.conversation_id]);

  useEffect(() => {
    const nextKey = `${scopeMode}:${selectedRec?.conversation_id ?? ""}`;
    if (scopeKeyRef.current !== null && scopeKeyRef.current !== nextKey) {
      requestSeqRef.current += 1;
      setLoading(false);
    }
    scopeKeyRef.current = nextKey;
  }, [scopeMode, selectedRec?.conversation_id]);

  useEffect(() => {
    return () => {
      requestSeqRef.current += 1;
    };
  }, []);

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

  const sendQuestion = async (rawText: string, replaceFailedId?: string) => {
    const question = rawText.trim();
    if (!question || loading) return;

    const reqSeq = ++requestSeqRef.current;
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
    ]);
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
