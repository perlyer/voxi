import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import {
  getDictationHistory,
  getDictationStatus,
  subscribeDictationState,
  toggleDictation,
} from "../../api";
import type { UiStrings } from "../../i18n";
import {
  DEFAULT_SHORTCUTS_SETTINGS,
  formatShortcutKeys,
  type AppSettings,
  type DictationHistoryItem,
  type DictationHudPosition,
} from "../../model";
import { KeyCombo, type SettingsCategory } from "./types";

export interface DictationTabProps {
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  platform: string;
  setCategory: Dispatch<SetStateAction<SettingsCategory>>;
  s: UiStrings["settings"];
}

export function DictationTab({
  draft,
  setDraft,
  platform,
  setCategory,
  s,
}: DictationTabProps) {
  const [dictHistory, setDictHistory] = useState<DictationHistoryItem[]>([]);
  const [dictating, setDictating] = useState(false);
  const [historyRefreshKey, setHistoryRefreshKey] = useState(0);
  const [copiedDictId, setCopiedDictId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const copiedTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let receivedLiveEvent = false;
    let unlisten: (() => void) | null = null;
    void Promise.resolve(
      subscribeDictationState((next) => {
        if (disposed || !next) return;
        receivedLiveEvent = true;
        setDictating(next.phase === "recording");
        if (next.phase === "done") {
          setHistoryRefreshKey((k) => k + 1);
        }
      }),
    )
      .then((fn) => {
        if (typeof fn !== "function") return;
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    void Promise.resolve(getDictationStatus())
      .then((initial) => {
        if (!disposed && !receivedLiveEvent && initial) {
          setDictating(initial.phase === "recording");
        }
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let active = true;
    void Promise.resolve(getDictationHistory())
      .then((items) => {
        if (active && Array.isArray(items)) setDictHistory(items);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [dictating, historyRefreshKey]);

  const isMac = platform === "macos";
  const combo =
    draft.shortcuts?.toggle_dictation ??
    DEFAULT_SHORTCUTS_SETTINGS.toggle_dictation;
  const hudPosition: DictationHudPosition =
    draft.dictation_hud_position === "top" ? "top" : "bottom";

  return (
    <>
      <section className="settings-card">
        <div className="settings-card__head">
          <h3>{s.dictationHeading}</h3>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            disabled={!(draft.dictation_enabled ?? true)}
            onClick={() => {
              void Promise.resolve(toggleDictation())
                .then((st) => {
                  if (mountedRef.current) {
                    setDictating(st?.phase === "recording");
                  }
                })
                .catch(() => {});
            }}
          >
            <span>{dictating ? s.dictationStopBtn : s.dictationStartBtn}</span>
          </button>
        </div>

        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.dictationEnabledLabel}</strong>
              <small>{s.dictationEnabledHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.dictation_enabled ?? true}
              onChange={(e) =>
                setDraft({ ...draft, dictation_enabled: e.target.checked })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.dictationAutoPasteLabel}</strong>
              <small>{s.dictationAutoPasteHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.dictation_auto_paste ?? true}
              onChange={(e) =>
                setDraft({ ...draft, dictation_auto_paste: e.target.checked })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.dictationAiPolishLabel}</strong>
              <small>{s.dictationAiPolishHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.dictation_ai_polish ?? false}
              onChange={(e) =>
                setDraft({ ...draft, dictation_ai_polish: e.target.checked })
              }
            />
          </label>
        </div>

        <div className="settings-field">
          <span>{s.dictationHudPositionLabel}</span>
          <div className="settings-row">
            {(["bottom", "top"] as const).map((pos) => (
              <button
                key={pos}
                type="button"
                className={`btn btn--compact ${
                  hudPosition === pos ? "btn--primary" : "btn--ghost"
                }`}
                onClick={() =>
                  setDraft({ ...draft, dictation_hud_position: pos })
                }
              >
                <span>{s.dictationHudPositions[pos]}</span>
              </button>
            ))}
          </div>
        </div>

        <div className="settings-row settings-row--between">
          <div className="settings-shortcut-inline">
            <KeyCombo keys={formatShortcutKeys(combo, isMac)} />
            <small className="settings-note">{s.dictationShortcutHint}</small>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={() => setCategory("shortcuts")}
          >
            <span>{s.dictationShortcutOpenBtn}</span>
          </button>
        </div>
      </section>

      <section className="settings-card">
        <h3>{s.dictationHistoryLabel}</h3>
        {dictHistory.length === 0 ? (
          <p className="settings-note">{s.dictationHistoryEmpty}</p>
        ) : (
          <ul className="dictation-history-list">
            {dictHistory.slice(0, 8).map((item) => (
              <li key={item.id} className="dictation-history-item">
                <span>{item.text}</span>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => {
                    void navigator.clipboard
                      ?.writeText(item.text)
                      .then(() => {
                        if (!mountedRef.current) return;
                        setCopiedDictId(item.id);
                        if (copiedTimerRef.current !== null) {
                          window.clearTimeout(copiedTimerRef.current);
                        }
                        copiedTimerRef.current = window.setTimeout(() => {
                          copiedTimerRef.current = null;
                          if (mountedRef.current) {
                            setCopiedDictId((cur) =>
                              cur === item.id ? null : cur,
                            );
                          }
                        }, 1500);
                      })
                      .catch(() => {});
                  }}
                >
                  <span>
                    {copiedDictId === item.id
                      ? s.dictationCopied
                      : s.dictationCopyBtn}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
