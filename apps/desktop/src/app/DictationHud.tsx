import { useEffect, useState } from "react";

import {
  cancelDictation,
  getDictationStatus,
  subscribeDictationState,
  toggleDictation,
} from "../api";
import { getStrings, localizeBackendError } from "../i18n";
import { formatMmSs, type DictationStatusView } from "../model";

const EQ_WEIGHTS = [0.65, 1.0, 0.8, 0.55] as const;

export function DictationHud() {
  const [status, setStatus] = useState<DictationStatusView>({
    phase: "idle",
    elapsed_ms: 0,
    level: 0,
    pasted: false,
  });

  useEffect(() => {
    document.documentElement.classList.add("voxi-hud-transparent");
    document.body.classList.add("voxi-hud-transparent");
    return () => {
      document.documentElement.classList.remove("voxi-hud-transparent");
      document.body.classList.remove("voxi-hud-transparent");
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let receivedLiveEvent = false;
    let unlisten: (() => void) | null = null;
    void subscribeDictationState((next) => {
      if (!disposed) {
        receivedLiveEvent = true;
        setStatus(next);
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    void getDictationStatus()
      .then((initial) => {
        if (!disposed && !receivedLiveEvent && initial) setStatus(initial);
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (status.phase !== "recording") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void cancelDictation();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [status.phase]);

  let lang = "ru";
  if (typeof window !== "undefined") {
    try {
      lang = window.localStorage.getItem("voxi.ui_language") ?? "ru";
    } catch {
      lang = "ru";
    }
  }
  const isEn = lang.toLowerCase().startsWith("en");
  const isMac =
    typeof navigator !== "undefined" &&
    /mac/i.test(navigator.platform || navigator.userAgent);
  const stopShortcutHint = isMac ? "⌘⇧6" : "Ctrl+Shift+6";
  const s = getStrings(lang).settings;
  const level = Math.max(0, Math.min(100, status.level ?? 0));

  const donePreview =
    status.text && status.text.trim().length > 0
      ? ` · ${status.text.trim().slice(0, 24)}`
      : "";
  const isRecordingOrIdle = status.phase === "recording" || status.phase === "idle";

  const errorText =
    status.phase === "error" && status.error
      ? localizeBackendError(status.error, lang)
      : (isEn ? "Error" : "Ошибка");

  return (
    <div className="dictation-hud-shell">
      <div
        className={`dictation-hud is-${status.phase}`}
        role="status"
        aria-live="polite"
        data-tauri-drag-region
      >
        <span
          className={`dictation-hud__dot is-${status.phase}`}
          aria-hidden="true"
        />

        {status.phase === "recording" && (
          <span className="dictation-hud__eq" aria-hidden="true">
            {EQ_WEIGHTS.map((weight, idx) => {
              const pct = Math.max(22, Math.min(100, Math.round(18 + level * weight * 0.85)));
              return (
                <span
                  key={idx}
                  className="dictation-hud__bar"
                  style={{ height: `${pct}%` }}
                />
              );
            })}
          </span>
        )}

        <span className="dictation-hud__label" data-tauri-drag-region>
          {status.phase === "recording" && (
            <span className="dictation-hud__timer">
              {formatMmSs(status.elapsed_ms)}
            </span>
          )}
          {status.phase === "idle" && (
            <span className="dictation-hud__timer">00:00</span>
          )}
          {status.phase === "transcribing" && (
            <>
              <span className="dictation-hud__spinner" aria-hidden="true" />
              <span>{s.dictationStatusTranscribing}</span>
            </>
          )}
          {status.phase === "done" && (
            <span title={donePreview ? status.text?.trim() : undefined}>
              {status.pasted ? s.dictationStatusDone : s.dictationStatusClipboard}
              {donePreview}
            </span>
          )}
          {status.phase === "error" && (
            <span title={errorText}>{errorText}</span>
          )}
        </span>

        {isRecordingOrIdle && (
          <div className="dictation-hud__actions">
            <button
              type="button"
              className="dictation-hud__stop"
              aria-label={isEn ? "Stop & paste" : "Остановить и вставить"}
              title={
                isEn
                  ? `Stop & paste (${stopShortcutHint})`
                  : `Остановить и вставить (${stopShortcutHint})`
              }
              onClick={() => void toggleDictation()}
            >
              <span className="dictation-hud__stop-square" aria-hidden="true" />
            </button>
            <button
              type="button"
              className="dictation-hud__cancel"
              aria-label={isEn ? "Cancel" : "Отмена"}
              title={isEn ? "Cancel (Esc)" : "Отмена (Esc)"}
              onClick={() => void cancelDictation()}
            >
              ×
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
