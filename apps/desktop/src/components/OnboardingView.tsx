import { useEffect, useState } from "react";

import { listAudioInputs } from "../api";
import { dispatchAsciiTransition } from "../asciiFx";
import { getStrings } from "../i18n";
import {
  ASR_MODELS,
  DEFAULT_SCREEN_CAPTURE_SETTINGS,
  defaultModelForEngine,
  engineBadgeLabel,
  formatStorageSize,
  modelsForEngine,
  type AppSettings,
  type AsrEngine,
  type AudioInputDevice,
  type CaptureScope,
  type DesktopViewState,
  type ModelId,
  type ScreenCaptureMode,
  type ScreenCaptureSettings,
  type TranscriptionMode,
  type WindowsEngineKind,
} from "../model";
import { AcousticWaveField, BrandMark } from "./BrandMark";
import {
  IconCheck,
  IconCpu,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconUpload,
} from "./icons";
import { SelectMenu } from "./SelectMenu";

export interface OnboardingViewProps {
  view: DesktopViewState;
  pending: boolean;
  pendingDownload: boolean;
  onComplete: () => void;
  onStartRecording: () => void;
  onImportAudio?: () => void;
  onUpdateSettings: (settings: AppSettings) => Promise<boolean | void>;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
  onCancelDownload: () => void;
  onCheckPreflight: () => void;
  onOpenPermissionSettings: (kind: "microphone" | "screen_recording") => void;
}

export function OnboardingView({
  view,
  pending,
  pendingDownload,
  onComplete,
  onStartRecording,
  onImportAudio,
  onUpdateSettings,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
  onCancelDownload,
  onCheckPreflight,
  onOpenPermissionSettings,
}: OnboardingViewProps) {
  const [step, setStep] = useState(0);
  const [modelFilter, setModelFilter] = useState<"recommended" | "ru" | "all">(
    "recommended",
  );
  const [audioInputs, setAudioInputs] = useState<AudioInputDevice[]>([]);
  const [newExcludedApp, setNewExcludedApp] = useState("");

  useEffect(() => {
    let active = true;
    void listAudioInputs()
      .then((list) => {
        if (active && Array.isArray(list)) {
          setAudioInputs(list);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const lang = view.settings.ui_language;
  const strings = getStrings(lang);
  const s = strings.onboarding;
  const setS = strings.settings;

  const download = view.engine.download_progress;
  const downloadPercent =
    download && download.total_bytes > 0
      ? Math.min(
          100,
          Math.round((download.received_bytes / download.total_bytes) * 100),
        )
      : 0;

  const activeEngine: AsrEngine = view.settings.asr_engine ?? "universal";
  const isUniversal = activeEngine === "universal";
  const isGigaAm = activeEngine === "giga_am";
  const activeModel =
    ASR_MODELS.find((m) => m.id === view.settings.model_id) ?? ASR_MODELS[0];
  const activeEngineReady = isUniversal
    ? (view.engine.universal_found ?? true)
    : isGigaAm
      ? view.engine.sherpa_found
      : view.engine.whisper_found;
  const activeEnginePath = isUniversal
    ? "transcribe-cpp"
    : isGigaAm
      ? view.engine.sherpa_path
      : view.engine.whisper_path;
  const allEngineModels = modelsForEngine(activeEngine);
  const visibleModels = isUniversal
    ? allEngineModels.filter((m) => {
        if (modelFilter === "all") return true;
        if (modelFilter === "ru") return Boolean(m.supportsRu);
        return (
          Boolean(m.recommended) ||
          m.id === view.settings.model_id ||
          view.engine.installed_models.includes(m.id)
        );
      })
    : allEngineModels;
  const readyForAsr = activeEngineReady && view.engine.active_model_installed;

  const screenCfg: ScreenCaptureSettings = {
    ...DEFAULT_SCREEN_CAPTURE_SETTINGS,
    ...(view.settings.screen_capture ?? {}),
    excluded_apps:
      view.settings.screen_capture?.excluded_apps ??
      DEFAULT_SCREEN_CAPTURE_SETTINGS.excluded_apps,
  };

  const selectedMicDevice = audioInputs.find(
    (d) =>
      view.settings.preferred_microphone &&
      (d.id === view.settings.preferred_microphone ||
        d.name === view.settings.preferred_microphone),
  );
  const defaultMicDevice = audioInputs.find((d) => d.is_default);
  const activeMicLabel =
    selectedMicDevice?.name ??
    defaultMicDevice?.name ??
    setS.micSystemDefault;
  const activeMicIsBluetooth = Boolean(
    (selectedMicDevice ?? defaultMicDevice)?.is_bluetooth,
  );

  const updateSettingsField = (patch: Partial<AppSettings>) => {
    void onUpdateSettings({
      ...view.settings,
      ...patch,
    });
  };

  const updateScreenField = (patch: Partial<ScreenCaptureSettings>) => {
    updateSettingsField({
      screen_capture: {
        ...screenCfg,
        ...patch,
      },
    });
  };

  const addExcludedApp = () => {
    const clean = newExcludedApp.trim();
    if (!clean) return;
    if (
      !screenCfg.excluded_apps.some(
        (app) => app.toLowerCase() === clean.toLowerCase(),
      )
    ) {
      updateScreenField({
        excluded_apps: [...screenCfg.excluded_apps, clean],
      });
    }
    setNewExcludedApp("");
  };

  const selectEngine = (nextEngine: AsrEngine) => {
    if (activeEngine === nextEngine) return;
    const installedForEngine = view.engine.installed_models.find(
      (id) => ASR_MODELS.find((m) => m.id === id)?.engine === nextEngine,
    );
    updateSettingsField({
      asr_engine: nextEngine,
      model_id: installedForEngine ?? defaultModelForEngine(nextEngine),
    });
  };

  const lastStep = s.steps.length - 1;
  const goToStep = (nextStep: number) => {
    const clamped = Math.max(0, Math.min(lastStep, nextStep));
    if (clamped === step) return;
    dispatchAsciiTransition(".onboard-panel");
    setStep(clamped);
  };

  const screenModeLabel =
    screenCfg.mode === "auto"
      ? setS.screenModes.auto
      : screenCfg.mode === "manual"
        ? setS.screenModes.manual
        : setS.screenModes.off;

  return (
    <section
      className="screen screen--onboarding"
      aria-label={s.screenLabel}
    >
      <header className="onboard-top">
        <div
          className="onboard-steps"
          role="tablist"
          aria-label={s.screenLabel}
        >
          {s.steps.map((label, idx) => (
            <button
              key={label}
              type="button"
              role="tab"
              aria-selected={step === idx}
              className={`onboard-step-chip ${
                step === idx ? "is-active" : idx < step ? "is-done" : ""
              }`}
              onClick={() => goToStep(idx)}
            >
              <span>{label}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          className="btn btn--ghost btn--compact"
          onClick={onComplete}
        >
          <span>{s.skip}</span>
        </button>
      </header>

      <div className="onboard-grid">
        <div className="onboard-brand-card">
          <div className="onboard-mic-anchor">
            <AcousticWaveField mood="idle" />
            <BrandMark
              className="brand-mark brand-mark--onboard-mic"
              showDots={false}
              mood="idle"
            />
          </div>
          <h1 className="brand brand--onboard">Voxi</h1>
          <span
            className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
          >
            <span className="engine-pill__icon" aria-hidden="true">
              {isUniversal ? (
                <IconCpu />
              ) : isGigaAm ? (
                <IconSber />
              ) : (
                <IconOpenAi />
              )}
            </span>
            <span>{engineBadgeLabel(view)}</span>
          </span>
          <p className="onboard-brand-card__meta">
            {view.engine.platform.toUpperCase()} · {activeModel.name}
          </p>
        </div>

        <div className="onboard-panel">
          <div key={step} className="onboard-panel__body">
            {download && (
              <div className="download-banner">
                <div className="download-banner__head">
                  <span>{setS.downloading(download.item)}</span>
                  <span>
                    {formatStorageSize(download.received_bytes, lang)}
                    {download.total_bytes > 0
                      ? ` / ${formatStorageSize(download.total_bytes, lang)} (${downloadPercent}%)`
                      : ""}
                  </span>
                </div>
                <div
                  className="processing-progress"
                  role="progressbar"
                  aria-label={setS.downloading(download.item)}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={downloadPercent}
                >
                  <div
                    className="processing-progress__fill"
                    style={{ width: `${downloadPercent}%` }}
                  />
                </div>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={onCancelDownload}
                >
                  <span>{setS.cancelDownload}</span>
                </button>
              </div>
            )}

            {step === 0 && (
              <>
                <h2 className="onboard-title">{s.welcomeTitle}</h2>
                <p className="onboard-copy">{s.welcomeCopy}</p>

                <div className="onboard-list">
                  <div className="onboard-check-row">
                    <div>
                      <div className="onboard-check-row__title">
                        {s.featureDualTrackTitle}
                      </div>
                      <div className="onboard-check-row__sub">
                        {s.featureDualTrackDesc}
                      </div>
                    </div>
                  </div>

                  <div className="onboard-check-row">
                    <div>
                      <div className="onboard-check-row__title">
                        {s.featureLocalTitle}
                      </div>
                      <div className="onboard-check-row__sub">
                        {s.featureLocalDesc}
                      </div>
                    </div>
                  </div>
                </div>

                <div className="onboard-lang-row">
                  <span className="onboard-check-row__sub">
                    {s.languageLabel}
                  </span>
                  <div className="onboard-lang-pills">
                    <button
                      type="button"
                      className={`btn btn--compact ${
                        lang !== "en" ? "btn--primary" : "btn--ghost"
                      }`}
                      onClick={() => updateSettingsField({ ui_language: "ru" })}
                    >
                      <span>Русский</span>
                    </button>
                    <button
                      type="button"
                      className={`btn btn--compact ${
                        lang === "en" ? "btn--primary" : "btn--ghost"
                      }`}
                      onClick={() => updateSettingsField({ ui_language: "en" })}
                    >
                      <span>English</span>
                    </button>
                  </div>
                </div>
              </>
            )}

            {step === 1 && (
              <>
                <h2 className="onboard-title">{s.envTitle}</h2>
                <p className="onboard-copy">{s.envCopy}</p>

                {audioInputs.length > 0 && (
                  <div className="onboard-list">
                    <div className="settings-grid-2">
                      <div className="settings-field">
                        <span>{setS.micPreferredLabel}</span>
                        <SelectMenu
                          ariaLabel={setS.micPreferredLabel}
                          value={view.settings.preferred_microphone ?? ""}
                          options={[
                            { value: "", label: setS.micSystemDefault },
                            ...audioInputs.map((d) => ({
                              value: d.id,
                              label: d.is_bluetooth
                                ? `${d.name} (Bluetooth)`
                                : d.name,
                            })),
                          ]}
                          onChange={(val) =>
                            updateSettingsField({
                              preferred_microphone: val || null,
                            })
                          }
                        />
                      </div>

                      {view.engine.platform === "macos" && (
                        <div className="settings-field">
                          <span>{setS.micClamshellLabel}</span>
                          <SelectMenu
                            ariaLabel={setS.micClamshellLabel}
                            value={view.settings.clamshell_microphone ?? ""}
                            options={[
                              { value: "", label: setS.micSystemDefault },
                              ...audioInputs.map((d) => ({
                                value: d.id,
                                label: d.is_bluetooth
                                  ? `${d.name} (Bluetooth)`
                                  : d.name,
                              })),
                            ]}
                            onChange={(val) =>
                              updateSettingsField({
                                clamshell_microphone: val || null,
                              })
                            }
                          />
                        </div>
                      )}
                    </div>
                    {activeMicIsBluetooth && (
                      <p className="settings-ai-status is-warn" role="status">
                        {setS.micBluetoothWarning}
                      </p>
                    )}
                  </div>
                )}

                <div className="onboard-list">
                  {view.engine.preflight_issues.length === 0 ? (
                    <div className="onboard-check-row">
                      <div className="onboard-check-row__title">
                        {s.envAllGood}
                      </div>
                      <span className="onboard-badge is-ok">OK</span>
                    </div>
                  ) : (
                    view.engine.preflight_issues.map((issue) => (
                      <div key={issue.id} className="onboard-check-row">
                        <div className="onboard-check-row__sub">
                          {issue.message}
                        </div>
                        <span
                          className={`onboard-badge ${
                            issue.fatal ? "is-fatal" : "is-warn"
                          }`}
                        >
                          {issue.fatal ? "ERR" : "WARN"}
                        </span>
                      </div>
                    ))
                  )}
                </div>

                <div className="onboard-btn-row">
                  {view.engine.platform === "macos" && (
                    <>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => onOpenPermissionSettings("microphone")}
                      >
                        <span>{s.micPermissionBtn}</span>
                      </button>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() =>
                          onOpenPermissionSettings("screen_recording")
                        }
                      >
                        <span>{s.screenPermissionBtn}</span>
                      </button>
                    </>
                  )}
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={onCheckPreflight}
                  >
                    <span>{s.recheckBtn}</span>
                  </button>
                </div>
              </>
            )}

            {step === 2 && (
              <>
                <h2 className="onboard-title">{s.modelTitle}</h2>
                <p className="onboard-copy">{s.modelCopy}</p>

                <div className="settings-field">
                  <span>{setS.asrEngineLabel}</span>
                  <div className="settings-row">
                    {(["universal", "whisper", "giga_am"] as AsrEngine[]).map(
                      (engineId) => (
                        <button
                          key={engineId}
                          type="button"
                          className={`btn btn--compact ${
                            activeEngine === engineId
                              ? "btn--primary"
                              : "btn--ghost"
                          }`}
                          onClick={() => selectEngine(engineId)}
                        >
                          <span>{setS.asrEngines[engineId]}</span>
                        </button>
                      ),
                    )}
                  </div>
                </div>

                {!isUniversal && !activeEngineReady && (
                  <div className="onboard-check-row">
                    <div className="onboard-check-row__sub">
                      {isGigaAm
                        ? setS.gigaAmMissingHint
                        : view.engine.platform === "macos"
                          ? s.macInstallHint
                          : s.engineMissingLabel}
                    </div>
                    {!isGigaAm && view.engine.can_auto_download_engine && (
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={() => onDownloadEngine("cpu")}
                      >
                        <span>{setS.downloadCpu}</span>
                      </button>
                    )}
                    {isGigaAm && view.engine.can_auto_download_sherpa && (
                      <button
                        type="button"
                        className="btn btn--primary btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={onDownloadSherpaEngine}
                      >
                        <span>
                          {setS.downloadSherpa(
                            view.engine.platform === "windows"
                              ? 30
                              : view.engine.platform === "linux"
                                ? 27
                                : 20,
                          )}
                        </span>
                      </button>
                    )}
                  </div>
                )}

                {isUniversal && (
                  <div
                    className="model-filter-pills"
                    role="tablist"
                    aria-label={setS.modelHeading}
                  >
                    {(
                      [
                        ["recommended", setS.modelFilterRecommended],
                        ["ru", setS.modelFilterRu],
                        ["all", setS.modelFilterAll],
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

                <div className="model-grid onboard-model-grid">
                  {visibleModels.map((m) => {
                    const installed = view.engine.installed_models.includes(
                      m.id,
                    );
                    const selected = view.settings.model_id === m.id;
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
                              {m.sizeMb} {setS.modelMb}
                            </span>
                            {m.badge && (
                              <span className="model-tag">{m.badge}</span>
                            )}
                          </strong>
                          <span className="model-card__desc">
                            {setS.modelSummary[m.id]}
                          </span>
                        </div>
                        <div className="model-card__actions">
                          {installed ? (
                            selected ? (
                              <span className="model-active-badge">
                                <IconCheck />
                                <span>{setS.activeBadge}</span>
                              </span>
                            ) : (
                              <button
                                type="button"
                                className="btn btn--ghost btn--compact model-select-btn"
                                onClick={() =>
                                  updateSettingsField({ model_id: m.id })
                                }
                              >
                                <span>{setS.selectBtn}</span>
                              </button>
                            )
                          ) : (
                            <button
                              type="button"
                              className="btn btn--primary btn--compact"
                              disabled={pendingDownload || download !== null}
                              onClick={() => onDownloadModel(m.id)}
                            >
                              <span>
                                {isDownloadingThis
                                  ? `${setS.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                                  : setS.downloadBtn}
                              </span>
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </>
            )}

            {step === 3 && (
              <>
                <h2 className="onboard-title">{s.screenTitle}</h2>
                <p className="onboard-copy">{s.screenCopy}</p>

                <div className="onboard-list">
                  <div className="settings-field">
                    <span>{setS.screenModeLabel}</span>
                    <div className="settings-row">
                      {(["off", "manual", "auto"] as ScreenCaptureMode[]).map(
                        (mode) => (
                          <button
                            key={mode}
                            type="button"
                            className={`btn btn--compact ${
                              screenCfg.mode === mode
                                ? "btn--primary"
                                : "btn--ghost"
                            }`}
                            onClick={() => updateScreenField({ mode })}
                          >
                            <span>{setS.screenModes[mode]}</span>
                          </button>
                        ),
                      )}
                    </div>
                  </div>

                  {screenCfg.mode !== "off" && (
                    <>
                      <div className="settings-grid-2">
                        <div className="settings-field">
                          <span>{setS.screenScopeLabel}</span>
                          <div className="settings-row">
                            {(["active_window", "display"] as CaptureScope[]).map(
                              (scope) => (
                                <button
                                  key={scope}
                                  type="button"
                                  className={`btn btn--compact ${
                                    screenCfg.scope === scope
                                      ? "btn--primary"
                                      : "btn--ghost"
                                  }`}
                                  onClick={() => updateScreenField({ scope })}
                                >
                                  <span>{setS.screenScopes[scope]}</span>
                                </button>
                              ),
                            )}
                          </div>
                        </div>

                        <div className="settings-field">
                          <span>{setS.screenResLabel}</span>
                          <div className="settings-row">
                            {[1920, 2560, 3840].map((dim) => (
                              <button
                                key={dim}
                                type="button"
                                className={`btn btn--compact ${
                                  screenCfg.max_dimension === dim
                                    ? "btn--primary"
                                    : "btn--ghost"
                                }`}
                                onClick={() =>
                                  updateScreenField({ max_dimension: dim })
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
                            <strong>{setS.screenOcrLabel}</strong>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={screenCfg.ocr_enabled}
                            onChange={(e) =>
                              updateScreenField({
                                ocr_enabled: e.target.checked,
                              })
                            }
                          />
                        </label>
                        <label className="settings-toggle">
                          <span>
                            <strong>{setS.screenAutoLinkAiLabel}</strong>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={screenCfg.auto_link_ai}
                            onChange={(e) =>
                              updateScreenField({
                                auto_link_ai: e.target.checked,
                              })
                            }
                          />
                        </label>
                      </div>

                      <div className="settings-field">
                        <span>{setS.screenExcludedLabel}</span>
                        <div className="excluded-apps-editor">
                          {screenCfg.excluded_apps.map((app) => (
                            <span key={app} className="excluded-app-chip">
                              <span>{app}</span>
                              <button
                                type="button"
                                className="excluded-app-chip__remove"
                                aria-label={setS.screenExcludedRemove(app)}
                                onClick={() =>
                                  updateScreenField({
                                    excluded_apps: screenCfg.excluded_apps.filter(
                                      (item) => item !== app,
                                    ),
                                  })
                                }
                              >
                                ×
                              </button>
                            </span>
                          ))}
                          <input
                            type="text"
                            className="excluded-apps-editor__input"
                            placeholder={setS.screenExcludedPlaceholder}
                            value={newExcludedApp}
                            onChange={(e) => setNewExcludedApp(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") {
                                e.preventDefault();
                                addExcludedApp();
                              }
                            }}
                          />
                        </div>
                        {newExcludedApp.trim() && (
                          <div className="settings-row">
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={addExcludedApp}
                            >
                              <span>+</span>
                            </button>
                          </div>
                        )}
                      </div>
                    </>
                  )}
                </div>
              </>
            )}

            {step === 4 && (
              <>
                <h2 className="onboard-title">{s.doneTitle}</h2>
                <p className="onboard-copy">
                  {readyForAsr ? s.doneCopy : s.doneNeedsSetup}
                </p>

                <div className="onboard-list">
                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.doneEngineLabel}
                    </div>
                    <span
                      className={`onboard-badge ${
                        activeEngineReady ? "is-ok" : "is-warn"
                      }`}
                    >
                      {activeEngineReady
                        ? s.engineReadyLabel(
                            isUniversal ? null : activeEnginePath,
                            isUniversal
                              ? "transcribe-cpp"
                              : isGigaAm
                                ? "sherpa-onnx"
                                : "whisper",
                          )
                        : engineBadgeLabel(view)}
                    </span>
                  </div>

                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.doneModelLabel}
                    </div>
                    <span
                      className={`onboard-badge ${
                        view.engine.active_model_installed ? "is-ok" : "is-warn"
                      }`}
                    >
                      {activeModel.name}
                    </span>
                  </div>

                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.doneMicLabel}
                    </div>
                    <span className="onboard-badge is-ok">
                      {activeMicLabel}
                    </span>
                  </div>

                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.doneScreenLabel}
                    </div>
                    <span className="onboard-badge is-ok">
                      {screenModeLabel}
                    </span>
                  </div>

                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.doneModeLabel}
                    </div>
                    <div className="onboard-lang-pills">
                      {(["live", "post_call"] as TranscriptionMode[]).map(
                        (mode) => (
                          <button
                            key={mode}
                            type="button"
                            className={`btn btn--compact ${
                              view.settings.transcription_mode === mode
                                ? "btn--primary"
                                : "btn--ghost"
                            }`}
                            onClick={() =>
                              updateSettingsField({ transcription_mode: mode })
                            }
                          >
                            <span>
                              {mode === "live"
                                ? setS.modeLive
                                : setS.modePostCall}
                            </span>
                          </button>
                        ),
                      )}
                    </div>
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      </div>

      <footer className="onboard-footer">
        <button
          type="button"
          className="btn btn--ghost"
          disabled={step === 0}
          onClick={() => goToStep(step - 1)}
        >
          <span>{s.back}</span>
        </button>

        <div className="onboard-footer__actions">
          {step < lastStep ? (
            <button
              type="button"
              className="btn btn--primary"
              onClick={() => goToStep(step + 1)}
            >
              <span>{s.next}</span>
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn--ghost"
                onClick={onComplete}
              >
                <span>{s.finish}</span>
              </button>
              {onImportAudio && (
                <button
                  type="button"
                  className="btn btn--ghost btn--with-icon"
                  disabled={pending}
                  onClick={onImportAudio}
                >
                  <span className="btn__icon" aria-hidden="true">
                    <IconUpload />
                  </span>
                  <span>{strings.ready.importAudio}</span>
                </button>
              )}
              <button
                type="button"
                className="btn btn--primary btn--with-icon"
                disabled={pending}
                onClick={onStartRecording}
              >
                <span className="btn__icon btn__icon--rec" aria-hidden="true">
                  <IconRecordDot />
                </span>
                <span>{s.startFirstRecording}</span>
              </button>
            </>
          )}
        </div>
      </footer>
    </section>
  );
}
