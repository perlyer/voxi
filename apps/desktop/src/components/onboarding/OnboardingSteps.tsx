import type { Dispatch, SetStateAction } from "react";

import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import {
  engineBadgeLabel,
  type AppSettings,
  type AsrEngine,
  type AudioInputDevice,
  type CaptureScope,
  type DesktopViewState,
  type DownloadProgress,
  type ModelId,
  type ModelInfo,
  type ScreenCaptureMode,
  type ScreenCaptureSettings,
  type TranscriptionMode,
  type WindowsEngineKind,
} from "../../model";
import { AsrModelCard } from "../AsrModelCard";
import {
  MicSelectors,
  sherpaEstimatedSizeMb,
  type AsrModelFilter,
} from "../settingsShared";

export interface OnboardingStepsProps {
  step: number;
  view: DesktopViewState;
  lang: string;
  s: UiStrings["onboarding"];
  setS: UiStrings["settings"];
  activeEngine: AsrEngine;
  activeModel: ModelInfo;
  activeEnginePath: string | null;
  activeEngineReady: boolean;
  readyForAsr: boolean;
  download: DownloadProgress | null;
  downloadPercent: number;
  pendingDownload: boolean;
  audioInputs: AudioInputDevice[];
  activeMicLabel: string;
  activeMicIsBluetooth: boolean;
  screenCfg: ScreenCaptureSettings;
  screenModeLabel: string;
  newExcludedApp: string;
  setNewExcludedApp: Dispatch<SetStateAction<string>>;
  modelFilter: AsrModelFilter;
  setModelFilter: Dispatch<SetStateAction<AsrModelFilter>>;
  visibleModels: readonly ModelInfo[];
  updateSettingsField: (patch: Partial<AppSettings>) => void;
  updateScreenField: (patch: Partial<ScreenCaptureSettings>) => void;
  addExcludedApp: () => void;
  selectEngine: (engine: AsrEngine) => void;
  onCheckPreflight: () => void;
  onOpenPermissionSettings: (kind: "microphone" | "screen_recording") => void;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
}

export function OnboardingSteps({
  step,
  view,
  lang,
  s,
  setS,
  activeEngine,
  activeModel,
  activeEnginePath,
  activeEngineReady,
  readyForAsr,
  download,
  downloadPercent,
  pendingDownload,
  audioInputs,
  activeMicLabel,
  activeMicIsBluetooth,
  screenCfg,
  screenModeLabel,
  newExcludedApp,
  setNewExcludedApp,
  modelFilter,
  setModelFilter,
  visibleModels,
  updateSettingsField,
  updateScreenField,
  addExcludedApp,
  selectEngine,
  onCheckPreflight,
  onOpenPermissionSettings,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
}: OnboardingStepsProps) {
  const isUniversal = activeEngine === "universal";
  const isGigaAm = activeEngine === "giga_am";
  return (
    <>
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
                    <MicSelectors
                      audioInputs={audioInputs}
                      platform={view.engine.platform}
                      preferredMicrophone={view.settings.preferred_microphone}
                      clamshellMicrophone={view.settings.clamshell_microphone}
                      preferredLabel={setS.micPreferredLabel}
                      clamshellLabel={setS.micClamshellLabel}
                      systemDefaultLabel={setS.micSystemDefault}
                      bluetoothWarning={setS.micBluetoothWarning}
                      showBluetoothWarning={activeMicIsBluetooth}
                      onChangePreferred={(val) =>
                        updateSettingsField({ preferred_microphone: val })
                      }
                      onChangeClamshell={(val) =>
                        updateSettingsField({ clamshell_microphone: val })
                      }
                    />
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
                            sherpaEstimatedSizeMb(view.engine.platform),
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
                    onKeyDown={(e) => handleTabListKeyDown(e)}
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
                    const installed = view.engine.installed_models.includes(m.id);
                    const selected = view.settings.model_id === m.id;
                    const isDownloadingThis = download !== null && download.item === m.name;
                    return (
                      <AsrModelCard
                        key={m.id}
                        model={m}
                        summary={setS.modelSummary[m.id]}
                        sizeUnitLabel={setS.modelMb}
                        installed={installed}
                        selected={selected}
                        activeLabel={setS.activeBadge}
                        useLabel={setS.selectBtn}
                        downloadLabel={setS.downloadBtn}
                        downloadingLabel={setS.downloadingInline}
                        isDownloadingThis={isDownloadingThis}
                        downloadDisabled={pendingDownload || download !== null}
                        downloadPercent={downloadPercent}
                        onSelect={() =>
                          updateSettingsField({
                            model_id: m.id,
                            custom_gguf_model_path: null,
                          })
                        }
                        onDownload={() => onDownloadModel(m.id)}
                      />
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
                            aria-label={setS.screenExcludedLabel}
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
                              aria-label={setS.screenExcludedAddBtn}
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
    </>
  );
}
