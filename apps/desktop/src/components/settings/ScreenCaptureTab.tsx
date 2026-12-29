import type { Dispatch, SetStateAction } from "react";

import type { UiStrings } from "../../i18n";
import type {
  AppSettings,
  CaptureScope,
  ScreenCaptureMode,
  ScreenCaptureSettings,
} from "../../model";
import { clampInt } from "./types";

export interface ScreenCaptureTabProps {
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  defaultScreen: ScreenCaptureSettings;
  excludedApps: readonly string[];
  setExcludedApps: Dispatch<SetStateAction<string[]>>;
  excludedAppInput: string;
  setExcludedAppInput: (value: string) => void;
  diskBudgetText: string;
  setDiskBudgetText: (value: string) => void;
  retentionDaysText: string;
  setRetentionDaysText: (value: string) => void;
  addExcludedApps: (raw: string) => void;
  removeExcludedApp: (appName: string) => void;
  s: UiStrings["settings"];
}

export function ScreenCaptureTab({
  draft,
  setDraft,
  defaultScreen,
  excludedApps,
  setExcludedApps,
  excludedAppInput,
  setExcludedAppInput,
  diskBudgetText,
  setDiskBudgetText,
  retentionDaysText,
  setRetentionDaysText,
  addExcludedApps,
  removeExcludedApp,
  s,
}: ScreenCaptureTabProps) {
  return (
              <>
                <section className="settings-card">
                  <h3>{s.screenHeading}</h3>
                  <p className="settings-note">{s.screenDesc}</p>

                  <div className="settings-field">
                    <span>{s.screenModeLabel}</span>
                    <div className="settings-row">
                      {(["off", "manual", "auto"] as ScreenCaptureMode[]).map((mode) => (
                        <button
                          key={mode}
                          type="button"
                          className={`btn btn--compact ${
                            (draft.screen_capture?.mode ?? "off") === mode
                              ? "btn--primary"
                              : "btn--ghost"
                          }`}
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...defaultScreen,
                                ...(prev.screen_capture ?? {}),
                                mode,
                              },
                            }))
                          }
                        >
                          <span>{s.screenModes[mode]}</span>
                        </button>
                      ))}
                    </div>
                  </div>

                  {(draft.screen_capture?.mode ?? "off") !== "off" && (
                    <>
                      <div className="settings-grid-2">
                        <div className="settings-field">
                          <span>{s.screenScopeLabel}</span>
                          <div className="settings-row">
                            {(["active_window", "display"] as CaptureScope[]).map(
                              (scope) => (
                                <button
                                  key={scope}
                                  type="button"
                                  className={`btn btn--compact ${
                                    (draft.screen_capture?.scope ?? "active_window") ===
                                    scope
                                      ? "btn--primary"
                                      : "btn--ghost"
                                  }`}
                                  onClick={() =>
                                    setDraft((prev) => ({
                                      ...prev,
                                      screen_capture: {
                                        ...defaultScreen,
                                        ...(prev.screen_capture ?? {}),
                                        scope,
                                      },
                                    }))
                                  }
                                >
                                  <span>{s.screenScopes[scope]}</span>
                                </button>
                              ),
                            )}
                          </div>
                        </div>

                        <div className="settings-field">
                          <span>{s.screenResLabel}</span>
                          <div className="settings-row">
                            {[1920, 2560, 3840].map((dim) => (
                              <button
                                key={dim}
                                type="button"
                                className={`btn btn--compact ${
                                  (draft.screen_capture?.max_dimension ?? 2560) === dim
                                    ? "btn--primary"
                                    : "btn--ghost"
                                }`}
                                onClick={() =>
                                  setDraft((prev) => ({
                                    ...prev,
                                    screen_capture: {
                                      ...defaultScreen,
                                      ...(prev.screen_capture ?? {}),
                                      max_dimension: dim,
                                    },
                                  }))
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
                            <strong>{s.screenOcrLabel}</strong>
                            <small>{s.screenOcrHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={
                              draft.screen_capture?.ocr_enabled ??
                              defaultScreen.ocr_enabled
                            }
                            onChange={(e) =>
                              setDraft((prev) => ({
                                ...prev,
                                screen_capture: {
                                  ...defaultScreen,
                                  ...(prev.screen_capture ?? {}),
                                  ocr_enabled: e.target.checked,
                                },
                              }))
                            }
                          />
                        </label>

                        <label className="settings-toggle">
                          <span>
                            <strong>{s.screenAutoLinkAiLabel}</strong>
                            <small>{s.screenAutoLinkAiHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={draft.screen_capture?.auto_link_ai ?? true}
                            onChange={(e) =>
                              setDraft((prev) => ({
                                ...prev,
                                screen_capture: {
                                  ...defaultScreen,
                                  ...(prev.screen_capture ?? {}),
                                  auto_link_ai: e.target.checked,
                                },
                              }))
                            }
                          />
                        </label>
                      </div>
                    </>
                  )}
                </section>

                {(draft.screen_capture?.mode ?? "off") !== "off" && (
                  <section className="settings-card">
                    <h3>{s.screenPrivacyHeading}</h3>

                    <div className="settings-field">
                      <span>{s.screenExcludedLabel}</span>
                      <div className="excluded-apps-editor">
                        {excludedApps.map((appName) => (
                          <span key={appName} className="excluded-app-chip">
                            <span>{appName}</span>
                            <button
                              type="button"
                              className="excluded-app-chip__remove"
                              aria-label={s.screenExcludedRemove(appName)}
                              onClick={() => removeExcludedApp(appName)}
                            >
                              ×
                            </button>
                          </span>
                        ))}
                        <input
                          type="text"
                          className="excluded-apps-editor__input"
                          aria-label={s.screenExcludedLabel}
                          placeholder={s.screenExcludedPlaceholder}
                          value={excludedAppInput}
                          onChange={(e) => setExcludedAppInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" || e.key === ",") {
                              e.preventDefault();
                              addExcludedApps(excludedAppInput);
                            } else if (
                              e.key === "Backspace" &&
                              excludedAppInput === "" &&
                              excludedApps.length > 0
                            ) {
                              setExcludedApps((prev) => prev.slice(0, -1));
                            }
                          }}
                          onBlur={() => {
                            if (excludedAppInput.trim()) {
                              addExcludedApps(excludedAppInput);
                            }
                          }}
                        />
                      </div>
                      <small className="settings-note">{s.screenExcludedHint}</small>
                    </div>

                    <div className="settings-grid-2">
                      <label className="settings-field">
                        <span>{s.screenDiskBudgetLabel}</span>
                        <input
                          type="number"
                          min={50}
                          max={10000}
                          value={diskBudgetText}
                          onChange={(e) => setDiskBudgetText(e.target.value)}
                          onBlur={(e) => {
                            const next = clampInt(e.target.value, 50, 10000, 500);
                            setDiskBudgetText(String(next));
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...defaultScreen,
                                ...(prev.screen_capture ?? {}),
                                disk_budget_mb: next,
                              },
                            }));
                          }}
                        />
                      </label>
                      <label className="settings-field">
                        <span>{s.screenRetentionLabel}</span>
                        <input
                          type="number"
                          min={1}
                          max={365}
                          value={retentionDaysText}
                          onChange={(e) => setRetentionDaysText(e.target.value)}
                          onBlur={(e) => {
                            const next = clampInt(e.target.value, 1, 365, 14);
                            setRetentionDaysText(String(next));
                            setDraft((prev) => ({
                              ...prev,
                              screen_capture: {
                                ...defaultScreen,
                                ...(prev.screen_capture ?? {}),
                                filmstrip_retention_days: next,
                              },
                            }));
                          }}
                        />
                      </label>
                    </div>

                  </section>
                )}
              </>
  );
}
