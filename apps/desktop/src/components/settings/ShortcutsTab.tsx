import type { Dispatch, SetStateAction } from "react";

import type { UiStrings } from "../../i18n";
import {
  DEFAULT_SHORTCUTS_SETTINGS,
  formatShortcutKeys,
  type AppSettings,
  type DesktopViewState,
  type ShortcutsSettings,
} from "../../model";
import { KeyCombo, type SettingsCategory } from "./types";

export interface ShortcutsTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  recordingShortcutKey: keyof ShortcutsSettings | null;
  setRecordingShortcutKey: Dispatch<SetStateAction<keyof ShortcutsSettings | null>>;
  setCategory: Dispatch<SetStateAction<SettingsCategory>>;
  s: UiStrings["settings"];
}

export function ShortcutsTab({
  view,
  draft,
  setDraft,
  recordingShortcutKey,
  setRecordingShortcutKey,
  setCategory,
  s,
}: ShortcutsTabProps) {
              const isMac = view.engine.platform === "macos";
              const mod = isMac ? "⌘" : "Ctrl";
              const shift = isMac ? "⇧" : "Shift";
              const screenOff = (draft.screen_capture?.mode ?? "off") === "off";
              const globalEnabled = draft.global_shortcut_enabled ?? true;
              const shortcutsCfg: ShortcutsSettings = {
                ...DEFAULT_SHORTCUTS_SETTINGS,
                ...(draft.shortcuts ?? {}),
              };
              const globalRows: Array<{
                field: keyof ShortcutsSettings;
                label: string;
                keys: readonly string[];
                requiresScreen?: boolean;
              }> = [
                {
                  field: "toggle_recording",
                  label: s.shortcutActions.recordToggle,
                  keys: formatShortcutKeys(shortcutsCfg.toggle_recording, isMac),
                },
                {
                  field: "quick_screenshot",
                  label: s.shortcutActions.quickSnap,
                  keys: formatShortcutKeys(shortcutsCfg.quick_screenshot, isMac),
                  requiresScreen: true,
                },
                {
                  field: "quick_annotate",
                  label: s.shortcutActions.quickAnnotate,
                  keys: formatShortcutKeys(shortcutsCfg.quick_annotate, isMac),
                  requiresScreen: true,
                },
                {
                  field: "toggle_screen_pause",
                  label: s.shortcutActions.pauseScreen,
                  keys: formatShortcutKeys(shortcutsCfg.toggle_screen_pause, isMac),
                  requiresScreen: true,
                },
                {
                  field: "toggle_dictation",
                  label: s.shortcutActions.dictationToggle,
                  keys: formatShortcutKeys(shortcutsCfg.toggle_dictation, isMac),
                },
              ];
              const appRows: Array<{ label: string; keys: readonly string[] }> = [
                { label: s.shortcutActions.searchCalls, keys: [mod, "K"] },
                { label: s.shortcutActions.searchTranscript, keys: [mod, "F"] },
                { label: s.shortcutActions.copyTranscript, keys: [mod, shift, "C"] },
                { label: s.shortcutActions.openSettings, keys: [mod, ","] },
              ];
              const mediaRows: Array<{
                label: string;
                keys: readonly string[];
                pairKeys?: readonly string[];
              }> = [
                { label: s.shortcutActions.playPause, keys: ["Space"] },
                { label: s.shortcutActions.seekAudio, keys: ["←"], pairKeys: ["→"] },
                { label: s.shortcutActions.undoMarkup, keys: [mod, "Z"] },
                { label: s.shortcutActions.redoMarkup, keys: [mod, shift, "Z"] },
              ];

              const comboCounts = new Map<string, number>();
              for (const row of globalRows) {
                const norm = (shortcutsCfg[row.field] ?? "").trim().toLowerCase();
                if (!norm) continue;
                comboCounts.set(norm, (comboCounts.get(norm) ?? 0) + 1);
              }
              const duplicateCombo = Array.from(comboCounts.entries()).find(
                ([, count]) => count > 1,
              )?.[0];

              return (
                <>
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.shortcutsGlobalHeading}</h3>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => {
                          setRecordingShortcutKey(null);
                          setDraft((prev) => ({
                            ...prev,
                            shortcuts: { ...DEFAULT_SHORTCUTS_SETTINGS },
                          }));
                        }}
                      >
                        <span>{s.shortcutResetBtn}</span>
                      </button>
                    </div>
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.globalShortcutLabel}</strong>
                        <small>{s.globalShortcutHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        checked={globalEnabled}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            global_shortcut_enabled: e.target.checked,
                          })
                        }
                      />
                    </label>
                    <ul
                      className={`shortcut-list${globalEnabled ? "" : " is-muted"}`}
                    >
                      {globalRows.map((row) => {
                        const isRecordingThis = recordingShortcutKey === row.field;
                        const norm = (shortcutsCfg[row.field] ?? "")
                          .trim()
                          .toLowerCase();
                        const isDuplicate =
                          norm !== "" && (comboCounts.get(norm) ?? 0) > 1;
                        return (
                          <li
                            key={row.field}
                            className={`shortcut-row${isDuplicate ? " is-duplicate" : ""}`}
                          >
                            <span className="shortcut-row__label">
                              <span>{row.label}</span>
                              {row.requiresScreen && screenOff && (
                                <button
                                  type="button"
                                  className="shortcut-row__tag"
                                  onClick={() => setCategory("screen")}
                                >
                                  {s.shortcutsScreenOffTag}
                                </button>
                              )}
                            </span>
                            <button
                              type="button"
                              className={`shortcut-capture-btn${isRecordingThis ? " is-recording" : ""}`}
                              disabled={!globalEnabled}
                              aria-pressed={isRecordingThis}
                              aria-label={`${row.label}: ${row.keys.join(" + ")}`}
                              title={s.shortcutRecordPrompt}
                              onClick={() =>
                                setRecordingShortcutKey(
                                  isRecordingThis ? null : row.field,
                                )
                              }
                            >
                              {isRecordingThis ? (
                                <span className="shortcut-capture-btn__prompt">
                                  {s.shortcutRecordPrompt}
                                </span>
                              ) : (
                                <KeyCombo keys={row.keys} />
                              )}
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                    {duplicateCombo && (
                      <p className="settings-ai-status is-warn" role="alert">
                        {s.duplicateShortcutWarning(
                          formatShortcutKeys(duplicateCombo, isMac).join(" + "),
                        )}
                      </p>
                    )}
                  </section>

                  <section className="settings-card">
                    <h3>{s.shortcutsAppHeading}</h3>
                    <ul className="shortcut-list">
                      {appRows.map((row) => (
                        <li key={row.label} className="shortcut-row">
                          <span className="shortcut-row__label">{row.label}</span>
                          <KeyCombo keys={row.keys} />
                        </li>
                      ))}
                    </ul>
                  </section>

                  <section className="settings-card">
                    <h3>{s.shortcutsMediaHeading}</h3>
                    <ul className="shortcut-list">
                      {mediaRows.map((row) => (
                        <li key={row.label} className="shortcut-row">
                          <span className="shortcut-row__label">{row.label}</span>
                          {row.pairKeys ? (
                            <span className="shortcut-pair">
                              <KeyCombo keys={row.keys} />
                              <span className="shortcut-pair__sep" aria-hidden="true">
                                /
                              </span>
                              <KeyCombo keys={row.pairKeys} />
                            </span>
                          ) : (
                            <KeyCombo keys={row.keys} />
                          )}
                        </li>
                      ))}
                    </ul>
                  </section>
                </>
              );
}
