import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import { pickCustomGgufModel, unloadAsrModel } from "../../api";
import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import type {
  AppSettings,
  AsrEngine,
  BackendMode,
  DesktopViewState,
  DownloadProgress,
  ModelId,
  ModelInfo,
  TranscriptionMode,
  WindowsEngineKind,
} from "../../model";
import { AsrModelCard } from "../AsrModelCard";
import { IconCpu, IconOpenAi, IconSber, IconTrash } from "../icons";
import { SelectMenu } from "../SelectMenu";
import {
  sherpaEstimatedSizeMb,
  type AsrModelFilter,
} from "../settingsShared";

export interface SpeechTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  vocabText: string;
  setVocabText: (value: string) => void;
  languages: ReadonlyArray<{ code: string; label: string }>;
  backendOptions: ReadonlyArray<{ value: BackendMode; label: string }>;
  activeEngine: AsrEngine;
  isUniversal: boolean;
  isGigaAm: boolean;
  activeEngineReady: boolean;
  activeEnginePath: string | null;
  visibleModels: readonly ModelInfo[];
  modelFilter: AsrModelFilter;
  setModelFilter: (value: AsrModelFilter) => void;
  download: DownloadProgress | null;
  downloadPercent: number;
  pendingDownload: boolean;
  s: UiStrings["settings"];
  selectAsrEngine: (engine: AsrEngine) => void;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
  openCleanupDialog: () => Promise<void>;
}

export function SpeechTab({
  view,
  draft,
  setDraft,
  vocabText,
  setVocabText,
  languages,
  backendOptions,
  activeEngine,
  isUniversal,
  isGigaAm,
  activeEngineReady,
  activeEnginePath,
  visibleModels,
  modelFilter,
  setModelFilter,
  download,
  downloadPercent,
  pendingDownload,
  s,
  selectAsrEngine,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
  openCleanupDialog,
}: SpeechTabProps) {
  const [unloadingModel, setUnloadingModel] = useState(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  return (
    <>
      <section className="settings-card">
        <h3>{s.asrEngineLabel}</h3>
        <div className="settings-row">
          {(["universal", "whisper", "giga_am"] as AsrEngine[]).map((engineId) => (
            <button
              key={engineId}
              type="button"
              className={`btn btn--compact ai-preset-btn ${
                activeEngine === engineId ? "btn--primary" : "btn--ghost"
              }`}
              onClick={() => selectAsrEngine(engineId)}
            >
              <span className="ai-preset-btn__icon" aria-hidden="true">
                {engineId === "universal" ? (
                  <IconCpu />
                ) : engineId === "giga_am" ? (
                  <IconSber />
                ) : (
                  <IconOpenAi />
                )}
              </span>
              <span>{s.asrEngines[engineId]}</span>
            </button>
          ))}
        </div>
        <p className="settings-note">{s.asrEngineHints[activeEngine]}</p>
      </section>

      <section className="settings-card">
        <div className="settings-card__head">
          <h3>
            {isUniversal
              ? s.universalEngineHeading
              : isGigaAm
                ? s.gigaAmHeading
                : s.engineHeading}
          </h3>
          <span
            className={`engine-status-badge ${
              activeEngineReady ? "is-ready" : "is-missing"
            }`}
          >
            <span className="status-dot" aria-hidden="true" />
            <span>
              {isUniversal
                ? s.universalBuiltInBadge
                : activeEngineReady
                  ? s.engineStatusReady
                  : s.engineStatusMissing}
            </span>
          </span>
        </div>

        {isUniversal ? (
          <>
            <div className="settings-grid-2">
              <div className="settings-field">
                <span>{s.modelUnloadLabel}</span>
                <SelectMenu
                  ariaLabel={s.modelUnloadLabel}
                  value={String(draft.model_unload_timeout_secs ?? 300)}
                  options={[
                    { value: "0", label: s.modelUnloadOptions["0"] },
                    { value: "120", label: s.modelUnloadOptions["120"] },
                    { value: "300", label: s.modelUnloadOptions["300"] },
                    { value: "900", label: s.modelUnloadOptions["900"] },
                  ]}
                  onChange={(val) =>
                    setDraft({
                      ...draft,
                      model_unload_timeout_secs: Number(val),
                    })
                  }
                />
              </div>
              <div className="settings-field">
                <span>{s.customGgufLabel}</span>
                <div className="settings-row">
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={() => {
                      void pickCustomGgufModel()
                        .then((picked) => {
                          if (picked && mountedRef.current) {
                            setDraft((prev) => ({
                              ...prev,
                              custom_gguf_model_path: picked,
                            }));
                          }
                        })
                        .catch(() => {});
                    }}
                  >
                    <span>{s.customGgufChooseBtn}</span>
                  </button>
                  {draft.custom_gguf_model_path && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() =>
                        setDraft((prev) => ({
                          ...prev,
                          custom_gguf_model_path: null,
                        }))
                      }
                    >
                      <span>{s.customGgufClearBtn}</span>
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={unloadingModel}
                    onClick={() => {
                      setUnloadingModel(true);
                      void unloadAsrModel()
                        .catch(() => {})
                        .finally(() => {
                          if (mountedRef.current) setUnloadingModel(false);
                        });
                    }}
                  >
                    <span>{s.unloadNowBtn}</span>
                  </button>
                </div>
              </div>
            </div>
            {draft.custom_gguf_model_path && (
              <div className="settings-path-row">
                <span>GGUF</span>
                <code>{draft.custom_gguf_model_path}</code>
              </div>
            )}
          </>
        ) : (
          <>
            {activeEngineReady && activeEnginePath ? (
              <div className="settings-path-row">
                <span>{s.engineBinaryLabel}</span>
                <code>{activeEnginePath}</code>
              </div>
            ) : (
              <p className="settings-note">
                {isGigaAm ? s.gigaAmMissingHint : s.engineMissingHint}
              </p>
            )}

            {!isGigaAm && view.engine.can_auto_download_engine && (
              <div className="settings-row">
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={pendingDownload || download !== null}
                  onClick={() => onDownloadEngine("cpu")}
                >
                  {s.downloadCpu}
                </button>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={pendingDownload || download !== null}
                  onClick={() => onDownloadEngine("cuda")}
                >
                  {s.downloadCuda}
                </button>
              </div>
            )}

            {isGigaAm &&
              !view.engine.sherpa_found &&
              view.engine.can_auto_download_sherpa && (
                <div className="settings-row">
                  <button
                    type="button"
                    className="btn btn--primary btn--compact"
                    disabled={pendingDownload || download !== null}
                    onClick={onDownloadSherpaEngine}
                  >
                    <span>
                      {download &&
                      download.item.toLowerCase().includes("sherpa")
                        ? `${s.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                        : s.downloadSherpa(
                            sherpaEstimatedSizeMb(view.engine.platform),
                          )}
                    </span>
                  </button>
                </div>
              )}

            <label className="settings-field">
              <span>
                {isGigaAm ? s.customSherpaPathLabel : s.customPathLabel}
              </span>
              <input
                type="text"
                placeholder={s.customPathPlaceholderAuto}
                value={
                  isGigaAm
                    ? (draft.custom_sherpa_path ?? "")
                    : (draft.custom_binary_path ?? "")
                }
                onChange={(e) =>
                  setDraft(
                    isGigaAm
                      ? { ...draft, custom_sherpa_path: e.target.value }
                      : { ...draft, custom_binary_path: e.target.value },
                  )
                }
              />
            </label>
          </>
        )}
      </section>

      <section className="settings-card">
        <div className="settings-card__head">
          <h3>{s.modelHeading}</h3>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={() => void openCleanupDialog()}
          >
            <IconTrash />
            <span>{s.cleanupOpenBtn}</span>
          </button>
        </div>
        {isUniversal && (
          <div
            className="model-filter-pills"
            role="tablist"
            aria-label={s.modelHeading}
            onKeyDown={(e) => handleTabListKeyDown(e)}
          >
            {(
              [
                ["recommended", s.modelFilterRecommended],
                ["ru", s.modelFilterRu],
                ["all", s.modelFilterAll],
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
        <div className="model-grid">
          {visibleModels.map((m) => {
            const installed = view.engine.installed_models.includes(m.id);
            const selected = draft.model_id === m.id;
            const isDownloadingThis =
              download !== null && download.item === m.name;
            return (
              <AsrModelCard
                key={m.id}
                model={m}
                summary={s.modelSummary[m.id]}
                sizeUnitLabel={s.modelMb}
                installed={installed}
                selected={selected}
                activeLabel={s.activeBadge}
                useLabel={s.selectBtn}
                downloadLabel={s.downloadBtn}
                downloadingLabel={s.downloadingInline}
                isDownloadingThis={isDownloadingThis}
                downloadDisabled={pendingDownload || download !== null}
                downloadPercent={downloadPercent}
                selectVariant="ghost"
                downloadVariant="primary"
                onSelect={() =>
                  setDraft({
                    ...draft,
                    model_id: m.id,
                    custom_gguf_model_path: null,
                    engine_models: {
                      ...(draft.engine_models ?? {}),
                      [activeEngine]: m.id,
                    },
                  })
                }
                onDownload={() => onDownloadModel(m.id)}
              />
            );
          })}
        </div>
      </section>

      <section className="settings-card">
        <h3>{s.paramsHeading}</h3>
        <div className="settings-grid-2">
          <div className="settings-field">
            <span>{s.modeLabel}</span>
            <SelectMenu
              ariaLabel={s.modeLabel}
              value={draft.transcription_mode}
              options={[
                { value: "live", label: s.modeLive },
                { value: "post_call", label: s.modePostCall },
              ]}
              onChange={(value) =>
                setDraft({
                  ...draft,
                  transcription_mode: value as TranscriptionMode,
                })
              }
            />
          </div>

          {isGigaAm ? (
            <div className="settings-field">
              <span>{s.languageLabel}</span>
              <div className="settings-readonly-pill">
                {s.gigaAmLanguageNote}
              </div>
            </div>
          ) : (
            <>
              <div className="settings-field">
                <span>{s.languageLabel}</span>
                <SelectMenu
                  ariaLabel={s.languageLabel}
                  value={draft.language}
                  options={languages.map((l) => ({
                    value: l.code,
                    label: l.label,
                  }))}
                  onChange={(value) => setDraft({ ...draft, language: value })}
                />
              </div>

              <div className="settings-field">
                <span>{s.backendLabel}</span>
                <SelectMenu
                  ariaLabel={s.backendLabel}
                  value={draft.backend}
                  options={backendOptions}
                  onChange={(value) =>
                    setDraft({
                      ...draft,
                      backend: value as BackendMode,
                    })
                  }
                />
              </div>
            </>
          )}
        </div>

        <label className="settings-field">
          <span>{s.vocabLabel}</span>
          <input
            type="text"
            placeholder="Kubernetes, PostgreSQL, Tauri, TypeScript"
            value={vocabText}
            onChange={(e) => setVocabText(e.target.value)}
          />
        </label>

        <label className="settings-toggle">
          <span>
            <strong>{s.removeFillersLabel}</strong>
            <small>{s.removeFillersHint}</small>
          </span>
          <input
            type="checkbox"
            className="settings-switch"
            checked={draft.remove_filler_words ?? false}
            onChange={(e) =>
              setDraft({ ...draft, remove_filler_words: e.target.checked })
            }
          />
        </label>
      </section>
    </>
  );
}
