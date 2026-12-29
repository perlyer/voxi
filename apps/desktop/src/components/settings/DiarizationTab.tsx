import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import { pickDiarizationFile, testDiarizationEndpoint } from "../../api";
import type { UiStrings } from "../../i18n";
import {
  DEFAULT_DIARIZATION_SETTINGS,
  DIARIZATION_MODELS,
  type AppSettings,
  type DesktopViewState,
  type DiarizationModelInfo,
  type DiarizationProvider,
  type DiarizationScope,
  type DiarizationSettings,
  type DownloadProgress,
} from "../../model";
import { SelectMenu } from "../SelectMenu";
import { sherpaEstimatedSizeMb } from "../settingsShared";

export interface DiarizationTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  download: DownloadProgress | null;
  downloadPercent: number;
  pendingDownload: boolean;
  onDownloadSherpaEngine: () => void;
  onDownloadDiarizationModel?: (modelId: string) => void;
  s: UiStrings["settings"];
}

const LOCAL_HTTP_PRESETS: ReadonlyArray<{ label: string; url: string }> = [
  { label: "Pyannote / WhisperX", url: "http://127.0.0.1:8000/diarize" },
  { label: "Custom", url: "" },
];

const CLOUD_PRESETS: ReadonlyArray<{ label: string; url: string }> = [
  { label: "Pyannote.ai", url: "https://api.pyannote.ai/v1/diarize" },
  { label: "Deepgram", url: "https://api.deepgram.com/v1/listen?diarize=true" },
  { label: "Custom", url: "" },
];

export function DiarizationTab({
  view,
  draft,
  setDraft,
  download,
  downloadPercent,
  pendingDownload,
  onDownloadSherpaEngine,
  onDownloadDiarizationModel,
  s,
}: DiarizationTabProps) {
  const [testingEndpoint, setTestingEndpoint] = useState(false);
  const [endpointStatus, setEndpointStatus] = useState<{
    ok: boolean;
    message: string;
  } | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const diar: DiarizationSettings = {
    ...DEFAULT_DIARIZATION_SETTINGS,
    enabled: draft.diarization?.enabled ?? draft.diarize_other_track ?? false,
    max_speakers:
      draft.diarization?.max_speakers ?? draft.diarization_max_speakers ?? 4,
    custom_dir:
      draft.diarization?.custom_dir ?? draft.custom_diarization_dir ?? null,
    ...(draft.diarization ?? {}),
  };

  const updateDiar = (patch: Partial<DiarizationSettings>) => {
    setDraft((prev) => {
      const current: DiarizationSettings = {
        ...DEFAULT_DIARIZATION_SETTINGS,
        enabled: prev.diarization?.enabled ?? prev.diarize_other_track ?? false,
        max_speakers:
          prev.diarization?.max_speakers ?? prev.diarization_max_speakers ?? 4,
        custom_dir:
          prev.diarization?.custom_dir ?? prev.custom_diarization_dir ?? null,
        ...(prev.diarization ?? {}),
      };
      const next: DiarizationSettings = { ...current, ...patch };
      return {
        ...prev,
        diarization: next,
        diarize_other_track: next.enabled,
        diarization_max_speakers: next.max_speakers,
        custom_diarization_dir: next.custom_dir,
      };
    });
  };

  const installedIds = view.engine.installed_diarization_models ?? [];
  const sherpaReady = Boolean(
    view.engine.sherpa_diarizer_found || view.engine.sherpa_found,
  );
  const segModels = DIARIZATION_MODELS.filter((m) => m.kind === "segmentation");
  const embModels = DIARIZATION_MODELS.filter((m) => m.kind === "embedding");

  const renderModelList = (
    models: readonly DiarizationModelInfo[],
    selectedId: string,
    onSelect: (id: string) => void,
  ) => (
    <div className="diar-model-list">
      {models.map((m) => {
        const installed = installedIds.includes(m.id);
        const selected = selectedId === m.id;
        const isDownloadingThis =
          download !== null &&
          (download.item === m.id || download.item === m.name);
        return (
          <div
            key={m.id}
            className={`diar-model-row${selected ? " is-selected" : ""}`}
          >
            <div className="diar-model-row__info">
              <div className="diar-model-row__title">
                <strong>{m.name}</strong>
                <span className="diar-model-row__size">{m.sizeMb} {s.modelMb}</span>
                {installed && (
                  <span className="diar-model-row__badge">
                    {selected ? s.diarizeModelSelectedBadge : s.diarizeInstalledBadge}
                  </span>
                )}
              </div>
              <small>{s.diarizeModelSummaries[m.id] ?? ""}</small>
            </div>
            <div className="diar-model-row__actions">
              {installed ? (
                <button
                  type="button"
                  className={`btn btn--compact ${selected ? "btn--primary" : "btn--ghost"}`}
                  onClick={() => onSelect(m.id)}
                >
                  <span>{selected ? s.activeBadge : s.selectBtn}</span>
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn--primary btn--compact"
                  disabled={
                    pendingDownload ||
                    download !== null ||
                    !onDownloadDiarizationModel
                  }
                  onClick={() => onDownloadDiarizationModel?.(m.id)}
                >
                  <span>
                    {isDownloadingThis
                      ? `${s.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                      : s.downloadBtn}
                  </span>
                </button>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );

  const pickFile = async (
    kind: "onnx" | "dir",
    field: "custom_segmentation_path" | "custom_embedding_path" | "custom_dir",
  ) => {
    try {
      const picked = await pickDiarizationFile(kind);
      if (picked && mountedRef.current) {
        updateDiar({ [field]: picked });
      }
    } catch {
      // User cancelled or dialog unavailable.
    }
  };

  const runEndpointTest = async () => {
    const url = (diar.endpoint_url ?? "").trim();
    if (!url || testingEndpoint) return;
    setTestingEndpoint(true);
    setEndpointStatus(null);
    try {
      const res = await testDiarizationEndpoint(url, diar.api_key);
      if (mountedRef.current) {
        setEndpointStatus(res);
      }
    } catch (err) {
      if (mountedRef.current) {
        setEndpointStatus({
          ok: false,
          message: err instanceof Error ? err.message : String(err),
        });
      }
    } finally {
      if (mountedRef.current) {
        setTestingEndpoint(false);
      }
    }
  };

  const providerList: DiarizationProvider[] = [
    "builtin",
    "sherpa_onnx",
    "local_http",
    "cloud",
  ];
  const presets =
    diar.provider === "cloud" ? CLOUD_PRESETS : LOCAL_HTTP_PRESETS;

  return (
    <>
      <section className="settings-card">
        <h3>{s.diarizeHeading}</h3>
        <p className="settings-note">{s.diarizeDesc}</p>
        <label className="settings-toggle">
          <span>
            <strong>{s.diarizeOtherLabel}</strong>
            <small>{s.diarizeOtherHint}</small>
          </span>
          <input
            type="checkbox"
            className="settings-switch"
            checked={diar.enabled}
            onChange={(e) => updateDiar({ enabled: e.target.checked })}
          />
        </label>

        {diar.enabled && (
          <div className="settings-field">
            <span>{s.diarizeProviderLabel}</span>
            <div className="settings-row">
              {providerList.map((prov) => (
                <button
                  key={prov}
                  type="button"
                  className={`btn btn--compact ${
                    diar.provider === prov ? "btn--primary" : "btn--ghost"
                  }`}
                  onClick={() => {
                    setEndpointStatus(null);
                    const nextUrl =
                      prov === "local_http" && !diar.endpoint_url
                        ? LOCAL_HTTP_PRESETS[0].url
                        : prov === "cloud" && !diar.endpoint_url
                          ? CLOUD_PRESETS[0].url
                          : diar.endpoint_url;
                    updateDiar({ provider: prov, endpoint_url: nextUrl });
                  }}
                >
                  <span>{s.diarizeProviders[prov]}</span>
                </button>
              ))}
            </div>
            <p className="settings-note">
              {s.diarizeProviderHints[diar.provider]}
            </p>
          </div>
        )}
      </section>

      {diar.enabled && diar.provider === "builtin" && (
        <section className="settings-card">
          <h3>{s.diarizeProviders.builtin}</h3>
          <p className="settings-note">{s.diarizeBuiltinNote}</p>
        </section>
      )}

      {diar.enabled && diar.provider === "sherpa_onnx" && (
        <>
          <section className="settings-card">
            <div className="settings-card__head">
              <h3>{s.diarizeSherpaEngineLabel}</h3>
              <span
                className={`engine-status-badge ${
                  sherpaReady ? "is-ready" : "is-missing"
                }`}
              >
                <span className="status-dot" aria-hidden="true" />
                <span>
                  {sherpaReady ? s.diarizeSherpaReady : s.diarizeSherpaMissing}
                </span>
              </span>
            </div>
            {!sherpaReady && view.engine.can_auto_download_sherpa && (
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
                      : `${s.diarizeSherpaDownloadBtn} (~${sherpaEstimatedSizeMb(view.engine.platform)} ${s.modelMb})`}
                  </span>
                </button>
              </div>
            )}
          </section>

          <section className="settings-card">
            <h3>{s.diarizeSegModelsHeading}</h3>
            {renderModelList(segModels, diar.segmentation_model_id, (id) =>
              updateDiar({
                segmentation_model_id: id,
                custom_segmentation_path: null,
              }),
            )}
            <div className="settings-field">
              <span>{s.diarizeCustomSegLabel}</span>
              <div className="settings-row">
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => void pickFile("onnx", "custom_segmentation_path")}
                >
                  <span>{s.diarizePickOnnxBtn}</span>
                </button>
                {diar.custom_segmentation_path && (
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={() => updateDiar({ custom_segmentation_path: null })}
                  >
                    <span>{s.diarizeClearPathBtn}</span>
                  </button>
                )}
              </div>
              {diar.custom_segmentation_path && (
                <div className="settings-path-row">
                  <span>ONNX</span>
                  <code>{diar.custom_segmentation_path}</code>
                </div>
              )}
            </div>
          </section>

          <section className="settings-card">
            <h3>{s.diarizeEmbModelsHeading}</h3>
            {renderModelList(embModels, diar.embedding_model_id, (id) =>
              updateDiar({
                embedding_model_id: id,
                custom_embedding_path: null,
              }),
            )}
            <div className="settings-field">
              <span>{s.diarizeCustomEmbLabel}</span>
              <div className="settings-row">
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => void pickFile("onnx", "custom_embedding_path")}
                >
                  <span>{s.diarizePickOnnxBtn}</span>
                </button>
                {diar.custom_embedding_path && (
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={() => updateDiar({ custom_embedding_path: null })}
                  >
                    <span>{s.diarizeClearPathBtn}</span>
                  </button>
                )}
              </div>
              {diar.custom_embedding_path && (
                <div className="settings-path-row">
                  <span>ONNX</span>
                  <code>{diar.custom_embedding_path}</code>
                </div>
              )}
            </div>
          </section>

          <section className="settings-card">
            <label className="settings-field">
              <span>{s.diarizeCustomDirLabel}</span>
              <div className="ai-input-action-row">
                <input
                  type="text"
                  placeholder={s.diarizeCustomDirPlaceholder}
                  value={diar.custom_dir ?? ""}
                  onChange={(e) =>
                    updateDiar({
                      custom_dir: e.target.value.trim() ? e.target.value : null,
                    })
                  }
                />
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => void pickFile("dir", "custom_dir")}
                >
                  <span>{s.diarizePickDirBtn}</span>
                </button>
              </div>
            </label>
          </section>
        </>
      )}

      {diar.enabled &&
        (diar.provider === "local_http" || diar.provider === "cloud") && (
          <section className="settings-card">
            <h3>{s.diarizeProviders[diar.provider]}</h3>
            <div className="settings-field">
              <span>{s.diarizePresetsLabel}</span>
              <div className="settings-row">
                {presets.map((preset) => {
                  const active =
                    preset.url !== "" &&
                    (diar.endpoint_url ?? "").trim() === preset.url;
                  return (
                    <button
                      key={preset.label}
                      type="button"
                      className={`btn btn--compact ${
                        active ? "btn--primary" : "btn--ghost"
                      }`}
                      onClick={() => {
                        setEndpointStatus(null);
                        updateDiar({
                          endpoint_url: preset.url || "",
                        });
                      }}
                    >
                      <span>{preset.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            <label className="settings-field">
              <span>{s.diarizeEndpointUrlLabel}</span>
              <input
                type="url"
                placeholder={s.diarizeEndpointUrlPlaceholder}
                value={diar.endpoint_url ?? ""}
                onChange={(e) => {
                  setEndpointStatus(null);
                  updateDiar({
                    endpoint_url: e.target.value.trim() ? e.target.value : null,
                  });
                }}
              />
            </label>

            <div className="settings-field">
              <span>{s.diarizeApiKeyLabel}</span>
              <div className="ai-input-action-row">
                <input
                  type="password"
                  aria-label={s.diarizeApiKeyLabel}
                  placeholder={s.diarizeApiKeyPlaceholder}
                  value={diar.api_key ?? ""}
                  onChange={(e) => {
                    setEndpointStatus(null);
                    updateDiar({
                      api_key: e.target.value.trim() ? e.target.value : null,
                    });
                  }}
                />
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={
                    testingEndpoint || !(diar.endpoint_url ?? "").trim()
                  }
                  onClick={() => void runEndpointTest()}
                >
                  <span>
                    {testingEndpoint
                      ? s.diarizeTestingEndpoint
                      : s.diarizeTestEndpointBtn}
                  </span>
                </button>
              </div>
            </div>

            {endpointStatus && (
              <p
                className={`settings-ai-status ${
                  endpointStatus.ok ? "is-ok" : "is-error"
                }`}
              >
                {endpointStatus.message}
              </p>
            )}
          </section>
        )}

      {diar.enabled && (
        <section className="settings-card">
          <h3>{s.diarizeParamsHeading}</h3>

          <div className="settings-field">
            <span>{s.diarizeScopeLabel}</span>
            <SelectMenu
              ariaLabel={s.diarizeScopeLabel}
              value={diar.scope}
              options={[
                { value: "other_only", label: s.diarizeScopes.other_only },
                { value: "all_tracks", label: s.diarizeScopes.all_tracks },
              ]}
              onChange={(val) =>
                updateDiar({ scope: val as DiarizationScope })
              }
            />
          </div>

          <div className="settings-grid-2">
            <div className="settings-field">
              <span>{s.diarizeMinSpeakersLabel}</span>
              <SelectMenu
                ariaLabel={s.diarizeMinSpeakersLabel}
                value={String(diar.min_speakers)}
                options={[
                  { value: "0", label: s.diarizeMinSpeakersAuto },
                  ...["1", "2", "3", "4", "5", "6", "7", "8"].map((n) => ({
                    value: n,
                    label: n,
                  })),
                ]}
                onChange={(val) => {
                  const nextMin = Number(val);
                  updateDiar({
                    min_speakers: nextMin,
                    ...(nextMin > 0 && nextMin > diar.max_speakers
                      ? { max_speakers: nextMin }
                      : {}),
                  });
                }}
              />
            </div>

            <div className="settings-field">
              <span>{s.diarizeMaxSpeakersLabel}</span>
              <SelectMenu
                ariaLabel={s.diarizeMaxSpeakersLabel}
                value={String(diar.max_speakers)}
                options={[
                  "2",
                  "3",
                  "4",
                  "5",
                  "6",
                  "7",
                  "8",
                  "10",
                  "12",
                ].map((n) => ({
                  value: n,
                  label: n,
                }))}
                onChange={(val) => {
                  const nextMax = Number(val);
                  updateDiar({
                    max_speakers: nextMax,
                    ...(diar.min_speakers > 0 && diar.min_speakers > nextMax
                      ? { min_speakers: nextMax }
                      : {}),
                  });
                }}
              />
            </div>
          </div>

          <div className="settings-field">
            <div className="diar-slider-head">
              <span>{s.diarizeThresholdLabel}</span>
              <span className="diar-slider-val">{diar.threshold_percent}%</span>
            </div>
            <input
              type="range"
              className="diar-slider"
              min={5}
              max={95}
              step={1}
              aria-label={s.diarizeThresholdLabel}
              value={diar.threshold_percent}
              onChange={(e) =>
                updateDiar({ threshold_percent: Number(e.target.value) })
              }
            />
            <div className="diar-slider-labels">
              <span>{s.diarizeThresholdLow}</span>
              <span>{s.diarizeThresholdHigh}</span>
            </div>
          </div>

          <div className="settings-field">
            <span>{s.diarizeMinSegmentLabel}</span>
            <SelectMenu
              ariaLabel={s.diarizeMinSegmentLabel}
              value={String(diar.min_segment_ms)}
              options={[300, 600, 1000, 1500].map((ms) => ({
                value: String(ms),
                label: s.diarizeMinSegmentMs(ms),
              }))}
              onChange={(val) =>
                updateDiar({ min_segment_ms: Number(val) })
              }
            />
          </div>

          <label className="settings-toggle">
            <span>
              <strong>{s.diarizeCalendarNamesLabel}</strong>
              <small>{s.diarizeCalendarNamesHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={diar.use_calendar_names}
              onChange={(e) =>
                updateDiar({ use_calendar_names: e.target.checked })
              }
            />
          </label>
        </section>
      )}
    </>
  );
}
