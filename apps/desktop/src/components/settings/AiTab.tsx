import type { Dispatch, SetStateAction } from "react";

import {
  AI_PRESETS,
  aiProfileKey,
  withSnapshottedProfile,
  type AiPreset,
} from "../../aiProviders";
import type { UiStrings } from "../../i18n";
import {
  formatStorageSize,
  type AiConfigProposal,
  type AiConnectionCheck,
  type AiProvider,
  type AiSettings,
  type AppSettings,
  type DesktopViewState,
  type DownloadProgress,
  type LocalAiProbe,
} from "../../model";
import {
  IconApple,
  IconCheck,
  IconClaude,
  IconGemini,
  IconLlamaCpp,
  IconLmStudio,
  IconOllama,
  IconOpenAi,
  IconRefresh,
  IconSparkles,
} from "../icons";
import { AiModelPicker } from "../AiModelPicker";
import { SelectMenu } from "../SelectMenu";
import { CUSTOM_AI_MODEL_VALUE } from "./types";

export interface AiTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  updateAi: (patch: Partial<AiSettings>) => void;
  selectAiProvider: (provider: AiProvider) => void;
  aiCheck: AiConnectionCheck | null;
  testingAi: boolean;
  startingLlama: boolean;
  showLocalApiKey: boolean;
  setShowLocalApiKey: Dispatch<SetStateAction<boolean>>;
  customAiModelMode: boolean;
  setCustomAiModelMode: Dispatch<SetStateAction<boolean>>;
  localProbes: readonly LocalAiProbe[];
  autoPickedModel: string | null;
  matchedPreset: AiPreset | undefined;
  aiModelChoices: ReadonlyArray<{ value: string; label: string }>;
  effectiveGgufPath: string;
  lang: string;
  download: DownloadProgress | null;
  pendingDownload: boolean;
  onResetPresetState: () => void;
  runAiTest: () => Promise<void>;
  handleStartLlama: () => Promise<void>;
  onStopLlamaServer?: () => void;
  onDownloadLlamaModel?: (modelId: string) => void;
  aiConfigInput: string;
  setAiConfigInput: (value: string) => void;
  aiConfigBusy: boolean;
  aiConfigError: string | null;
  aiConfigProposal: AiConfigProposal | null;
  setAiConfigProposal: Dispatch<SetStateAction<AiConfigProposal | null>>;
  aiConfigAppliedNote: string | null;
  runAiConfigProposal: () => Promise<void>;
  applyAiConfigProposal: () => void;
  s: UiStrings["settings"];
}

export function AiTab({
  view,
  draft,
  setDraft,
  updateAi,
  selectAiProvider,
  aiCheck,
  testingAi,
  startingLlama,
  showLocalApiKey,
  setShowLocalApiKey,
  customAiModelMode,
  setCustomAiModelMode,
  localProbes,
  autoPickedModel,
  matchedPreset,
  aiModelChoices,
  effectiveGgufPath,
  lang,
  download,
  pendingDownload,
  onResetPresetState,
  runAiTest,
  handleStartLlama,
  onStopLlamaServer,
  onDownloadLlamaModel,
  aiConfigInput,
  setAiConfigInput,
  aiConfigBusy,
  aiConfigError,
  aiConfigProposal,
  setAiConfigProposal,
  aiConfigAppliedNote,
  runAiConfigProposal,
  applyAiConfigProposal,
  s,
}: AiTabProps) {
  const llamaStatus = view.llama;

  return (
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
                                onResetPresetState();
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
                    <p className="settings-note">{s.aiConfigDisabledHint}</p>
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
                          ariaLabel={`${s.aiConfigTitle}: ${s.aiModelLabel}`}
                          onSelectAi={(nextAi) =>
                            setDraft((prev) => ({ ...prev, ai: nextAi }))
                          }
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
              </>
  );
}
