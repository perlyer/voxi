import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import {
  getUpcomingMeetings,
  openPermissionSettings,
  testWebhook,
} from "../../api";
import type { UiStrings } from "../../i18n";
import type {
  AppSettings,
  CalendarIcsSource,
  WebhookConfig,
  WebhookTrigger,
} from "../../model";
import { IconCheck, IconCopy } from "../icons";
import { SelectMenu } from "../SelectMenu";

export interface IntegrationsTabProps {
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  platform?: string;
  agentPrompt: string | null;
  agentPromptVisible: boolean;
  setAgentPromptVisible: Dispatch<SetStateAction<boolean>>;
  agentPromptCopied: boolean;
  mcpSnippet: string | null;
  mcpVisible: boolean;
  setMcpVisible: Dispatch<SetStateAction<boolean>>;
  mcpCopied: boolean;
  copyAgentPrompt: () => Promise<void>;
  copyMcpConfig: () => Promise<void>;
  s: UiStrings["settings"];
}

export function IntegrationsTab({
  draft,
  setDraft,
  platform,
  agentPrompt,
  agentPromptVisible,
  setAgentPromptVisible,
  agentPromptCopied,
  mcpSnippet,
  mcpVisible,
  setMcpVisible,
  mcpCopied,
  copyAgentPrompt,
  copyMcpConfig,
  s,
}: IntegrationsTabProps) {
  const [icsName, setIcsName] = useState("");
  const [icsUrl, setIcsUrl] = useState("");
  const [hookStatus, setHookStatus] = useState<
    Record<string, { ok: boolean; msg: string }>
  >({});
  const [testingHookId, setTestingHookId] = useState<string | null>(null);
  const [armedDeleteHookId, setArmedDeleteHookId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const armTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (armTimerRef.current !== null) {
        window.clearTimeout(armTimerRef.current);
      }
    };
  }, []);

  const cal = draft.calendar ?? {
    enabled: false,
    use_macos_eventkit: true,
    selected_calendars: [],
    ics_sources: [],
    auto_brief_enabled: false,
    auto_brief_minutes_before: 30,
  };
  const updateCal = (patch: Partial<typeof cal>) =>
    setDraft((prev) => ({
      ...prev,
      calendar: {
        ...(prev.calendar ?? cal),
        ...patch,
      },
    }));
  const addIcsSource = () => {
    const cleanUrl = icsUrl.trim();
    if (!cleanUrl) return;
    const item: CalendarIcsSource = {
      id: `ics-${Date.now()}`,
      name: icsName.trim() || "Calendar",
      url_or_path: cleanUrl,
      enabled: true,
    };
    updateCal({ ics_sources: [...cal.ics_sources, item] });
    setIcsName("");
    setIcsUrl("");
  };

  const hooks = draft.webhooks ?? [];
  const updateHook = (id: string, patch: Partial<WebhookConfig>) =>
    setDraft((prev) => ({
      ...prev,
      webhooks: (prev.webhooks ?? []).map((h) =>
        h.id === id ? { ...h, ...patch } : h,
      ),
    }));
  const addHook = () => {
    const next: WebhookConfig = {
      id: `wh-${Date.now()}`,
      name: "",
      url: "",
      enabled: true,
      trigger: "both",
      project_filter: null,
      auth_header: null,
    };
    setDraft((prev) => ({
      ...prev,
      webhooks: [...(prev.webhooks ?? []), next],
    }));
  };

  return (
    <>
      <section className="settings-card">
        <h3>{s.calendarHeading}</h3>
        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.calendarEnabledLabel}</strong>
              <small>{s.calendarEnabledHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={cal.enabled}
              onChange={(e) => updateCal({ enabled: e.target.checked })}
            />
          </label>
          {platform === "macos" && (
            <label className="settings-toggle">
              <span>
                <strong>{s.calendarEventKitLabel}</strong>
              </span>
              <input
                type="checkbox"
                className="settings-switch"
                disabled={!cal.enabled}
                checked={cal.use_macos_eventkit}
                onChange={(e) =>
                  updateCal({ use_macos_eventkit: e.target.checked })
                }
              />
            </label>
          )}
          <label className="settings-toggle">
            <span>
              <strong>{s.calendarAutoBriefLabel}</strong>
              <small>{s.calendarAutoBriefHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              disabled={!cal.enabled}
              checked={cal.auto_brief_enabled}
              onChange={(e) =>
                updateCal({ auto_brief_enabled: e.target.checked })
              }
            />
          </label>
        </div>
        {cal.enabled && (
          <>
            {platform === "macos" && (
              <div className="settings-row">
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => {
                    void Promise.resolve(getUpcomingMeetings(true)).catch(() => {
                      void openPermissionSettings("calendar").catch(() => {});
                    });
                  }}
                >
                  <span>{s.calendarGrantAccessBtn}</span>
                </button>
              </div>
            )}
            <div className="settings-field">
              <span>{s.calendarMinutesBeforeLabel}</span>
              <SelectMenu
                ariaLabel={s.calendarMinutesBeforeLabel}
                value={String(cal.auto_brief_minutes_before ?? 30)}
                options={[
                  { value: "15", label: s.calendarMinutesOption(15) },
                  { value: "30", label: s.calendarMinutesOption(30) },
                  { value: "60", label: s.calendarMinutesOption(60) },
                ]}
                onChange={(val) =>
                  updateCal({ auto_brief_minutes_before: Number(val) })
                }
              />
            </div>
            <div className="settings-field">
              <span>{s.calendarIcsLabel}</span>
              {cal.ics_sources.map((src) => (
                <div key={src.id} className="settings-row">
                  <input
                    type="checkbox"
                    aria-label={s.calendarIcsEnabledLabel(src.name)}
                    checked={src.enabled}
                    onChange={(e) =>
                      updateCal({
                        ics_sources: cal.ics_sources.map((x) =>
                          x.id === src.id
                            ? { ...x, enabled: e.target.checked }
                            : x,
                        ),
                      })
                    }
                  />
                  <span className="ics-source__label">
                    <strong>{src.name}</strong> · <code>{src.url_or_path}</code>
                  </span>
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={() =>
                      updateCal({
                        ics_sources: cal.ics_sources.filter(
                          (x) => x.id !== src.id,
                        ),
                      })
                    }
                  >
                    <span>{s.calendarIcsRemoveBtn}</span>
                  </button>
                </div>
              ))}
              <div className="settings-row">
                <input
                  type="text"
                  className="ics-input ics-input--name"
                  aria-label={s.calendarIcsNamePlaceholder}
                  placeholder={s.calendarIcsNamePlaceholder}
                  value={icsName}
                  onChange={(e) => setIcsName(e.target.value)}
                />
                <input
                  type="url"
                  className="ics-input ics-input--url"
                  aria-label={s.calendarIcsUrlPlaceholder}
                  placeholder={s.calendarIcsUrlPlaceholder}
                  value={icsUrl}
                  onChange={(e) => setIcsUrl(e.target.value)}
                />
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={addIcsSource}
                >
                  <span>{s.calendarIcsAddBtn}</span>
                </button>
              </div>
            </div>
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
              {agentPromptCopied ? s.aiAgentCopied : s.aiAgentCopyBtn}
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
            {agentPromptVisible ? s.aiAgentHidePrompt : s.aiAgentShowPrompt}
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

      <section className="settings-card">
        <div className="settings-card__head">
          <div>
            <h3>{s.webhooksHeading}</h3>
            <p className="settings-note">{s.webhooksDesc}</p>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={addHook}
          >
            <span>{s.webhookAddBtn}</span>
          </button>
        </div>
        {hooks.length === 0 ? (
          <p className="settings-note">{s.webhookEmpty}</p>
        ) : (
          hooks.map((hook) => {
            const st = hookStatus[hook.id];
            return (
              <div key={hook.id} className="webhook-card">
                <div className="settings-row">
                  <input
                    type="checkbox"
                    aria-label={s.webhookEnabledLabel}
                    checked={hook.enabled}
                    onChange={(e) =>
                      updateHook(hook.id, { enabled: e.target.checked })
                    }
                  />
                  <input
                    type="text"
                    className="webhook-card__name"
                    aria-label={s.webhookNamePlaceholder}
                    placeholder={s.webhookNamePlaceholder}
                    value={hook.name}
                    onChange={(e) =>
                      updateHook(hook.id, { name: e.target.value })
                    }
                  />
                  <SelectMenu
                    ariaLabel={s.webhookTriggerLabel}
                    value={hook.trigger}
                    options={[
                      {
                        value: "transcription",
                        label: s.webhookTriggerTranscription,
                      },
                      { value: "analysis", label: s.webhookTriggerAnalysis },
                      { value: "both", label: s.webhookTriggerBoth },
                    ]}
                    onChange={(val) =>
                      updateHook(hook.id, { trigger: val as WebhookTrigger })
                    }
                  />
                </div>
                <input
                  type="url"
                  aria-label={s.webhookUrlPlaceholder}
                  placeholder={s.webhookUrlPlaceholder}
                  value={hook.url}
                  onChange={(e) => updateHook(hook.id, { url: e.target.value })}
                />
                <div className="settings-grid-2">
                  <input
                    type="password"
                    aria-label={s.webhookAuthPlaceholder}
                    placeholder={s.webhookAuthPlaceholder}
                    value={hook.auth_header ?? ""}
                    onChange={(e) =>
                      updateHook(hook.id, {
                        auth_header: e.target.value.trim()
                          ? e.target.value
                          : null,
                      })
                    }
                  />
                  <input
                    type="text"
                    aria-label={s.webhookProjectPlaceholder}
                    placeholder={s.webhookProjectPlaceholder}
                    value={hook.project_filter ?? ""}
                    onChange={(e) =>
                      updateHook(hook.id, {
                        project_filter: e.target.value.trim()
                          ? e.target.value
                          : null,
                      })
                    }
                  />
                </div>
                <div className="settings-row">
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={testingHookId === hook.id}
                    onClick={() => {
                      setTestingHookId(hook.id);
                      void Promise.resolve(testWebhook(hook))
                        .then((res) => {
                          if (!mountedRef.current) return;
                          setHookStatus((prev) => ({
                            ...prev,
                            [hook.id]: { ok: res.ok, msg: res.message },
                          }));
                        })
                        .catch((err) => {
                          if (!mountedRef.current) return;
                          setHookStatus((prev) => ({
                            ...prev,
                            [hook.id]: { ok: false, msg: String(err) },
                          }));
                        })
                        .finally(() => {
                          if (!mountedRef.current) return;
                          setTestingHookId((cur) =>
                            cur === hook.id ? null : cur,
                          );
                        });
                    }}
                  >
                    <span>
                      {testingHookId === hook.id ? "…" : s.webhookTestBtn}
                    </span>
                  </button>
                  <button
                    type="button"
                    className={`btn btn--compact ${
                      armedDeleteHookId === hook.id
                        ? "btn--danger-inline"
                        : "btn--ghost"
                    }`}
                    onClick={() => {
                      if (armedDeleteHookId !== hook.id) {
                        setArmedDeleteHookId(hook.id);
                        if (armTimerRef.current !== null) {
                          window.clearTimeout(armTimerRef.current);
                        }
                        armTimerRef.current = window.setTimeout(() => {
                          armTimerRef.current = null;
                          if (mountedRef.current) {
                            setArmedDeleteHookId((cur) =>
                              cur === hook.id ? null : cur,
                            );
                          }
                        }, 3_000);
                        return;
                      }
                      setArmedDeleteHookId(null);
                      setDraft((prev) => ({
                        ...prev,
                        webhooks: (prev.webhooks ?? []).filter(
                          (h) => h.id !== hook.id,
                        ),
                      }));
                    }}
                  >
                    <span>
                      {armedDeleteHookId === hook.id
                        ? s.webhookDeleteConfirm
                        : s.webhookDeleteBtn}
                    </span>
                  </button>
                  {st && (
                    <span
                      className={`settings-ai-status ${
                        st.ok ? "is-ok" : "is-error"
                      }`}
                    >
                      {st.msg}
                    </span>
                  )}
                </div>
              </div>
            );
          })
        )}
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
    </>
  );
}
