import { useState } from "react";
import { OnboardingSteps } from "./onboarding/OnboardingSteps";

import { dispatchAsciiTransition } from "../asciiFx";
import { handleTabListKeyDown } from "../hooks/useTabListKeys";
import { getStrings } from "../i18n";
import {
  ASR_MODELS,
  DEFAULT_EXCLUDED_APPS,
  defaultModelForEngine,
  defaultScreenCaptureSettings,
  engineBadgeLabel,
  formatStorageSize,
  isActiveEngineFound,
  type AppSettings,
  type AsrEngine,
  type DesktopViewState,
  type ModelId,
  type ScreenCaptureSettings,
  type WindowsEngineKind,
} from "../model";
import { AcousticWaveField, BrandMark } from "./BrandMark";
import {
  IconCpu,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconUpload,
} from "./icons";
import {
  computeDownloadPercent,
  filterVisibleAsrModels,
  resolveActiveMicInfo,
  useAudioInputs,
  type AsrModelFilter,
} from "./settingsShared";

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
  const [modelFilter, setModelFilter] = useState<AsrModelFilter>("recommended");
  const audioInputs = useAudioInputs();
  const [newExcludedApp, setNewExcludedApp] = useState("");

  const lang = view.settings.ui_language;
  const strings = getStrings(lang);
  const s = strings.onboarding;
  const setS = strings.settings;

  const download = view.engine.download_progress;
  const downloadPercent = computeDownloadPercent(download);

  const activeEngine: AsrEngine = view.settings.asr_engine ?? "universal";
  const isUniversal = activeEngine === "universal";
  const isGigaAm = activeEngine === "giga_am";
  const activeModel =
    ASR_MODELS.find((m) => m.id === view.settings.model_id) ?? ASR_MODELS[0];
  const activeEngineReady = isActiveEngineFound(view);
  const activeEnginePath = isUniversal
    ? "transcribe-cpp"
    : isGigaAm
      ? view.engine.sherpa_path
      : view.engine.whisper_path;
  const visibleModels = filterVisibleAsrModels(
    activeEngine,
    modelFilter,
    view.settings.model_id,
    view.engine.installed_models,
  );
  const readyForAsr = activeEngineReady && view.engine.active_model_installed;

  const screenCfg: ScreenCaptureSettings = {
    ...defaultScreenCaptureSettings(view.engine.platform),
    ...(view.settings.screen_capture ?? {}),
    excluded_apps:
      view.settings.screen_capture?.excluded_apps ?? [...DEFAULT_EXCLUDED_APPS],
  };

  const {
    selectedDevice: selectedMicDevice,
    defaultDevice: defaultMicDevice,
    isBluetooth: activeMicIsBluetooth,
  } = resolveActiveMicInfo(audioInputs, view.settings.preferred_microphone);
  const activeMicLabel =
    selectedMicDevice?.name ??
    defaultMicDevice?.name ??
    setS.micSystemDefault;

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
      custom_gguf_model_path: null,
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
          onKeyDown={(e) => handleTabListKeyDown(e)}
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

            <OnboardingSteps
              step={step}
              view={view}
              lang={lang}
              s={s}
              setS={setS}
              activeEngine={activeEngine}
              activeModel={activeModel}
              activeEnginePath={activeEnginePath}
              activeEngineReady={activeEngineReady}
              readyForAsr={readyForAsr}
              download={download}
              downloadPercent={downloadPercent}
              pendingDownload={pendingDownload}
              audioInputs={audioInputs}
              activeMicLabel={activeMicLabel}
              activeMicIsBluetooth={activeMicIsBluetooth}
              screenCfg={screenCfg}
              screenModeLabel={screenModeLabel}
              newExcludedApp={newExcludedApp}
              setNewExcludedApp={setNewExcludedApp}
              modelFilter={modelFilter}
              setModelFilter={setModelFilter}
              visibleModels={visibleModels}
              updateSettingsField={updateSettingsField}
              updateScreenField={updateScreenField}
              addExcludedApp={addExcludedApp}
              selectEngine={selectEngine}
              onCheckPreflight={onCheckPreflight}
              onOpenPermissionSettings={onOpenPermissionSettings}
              onDownloadModel={onDownloadModel}
              onDownloadEngine={onDownloadEngine}
              onDownloadSherpaEngine={onDownloadSherpaEngine}
            />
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
