import { useEffect, useRef, useState } from "react";

import { addLiveBookmark, saveLiveMemo } from "../api";
import { renderAsciiLevelBadge } from "../asciiFx";
import { getStrings } from "../i18n";
import {
  DEFAULT_SHORTCUTS_SETTINGS,
  formatMmSs,
  formatShortcutKeys,
  type AsrEngine,
  type RecordingStatusView,
  type ShortcutsSettings,
  type TranscriptionMode,
} from "../model";
import { IconCamera, IconCheck, IconCopy, IconStop } from "./icons";

async function copyTextSafe(text: string): Promise<boolean> {
  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to execCommand fallback
    }
  }
  if (typeof document === "undefined") return false;
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    area.style.pointerEvents = "none";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(area);
    return ok;
  } catch {
    return false;
  }
}

const WAVE_SAMPLES = 64;
const MIC_SILENCE_WARNING_MS = 20_000;
const SYS_SILENCE_WARNING_MS = 25_000;
const BOTH_SILENCE_WARNING_MS = 25_000;

export interface RecordingViewProps {
  recording: RecordingStatusView;
  transcriptionMode: TranscriptionMode;
  asrEngine?: AsrEngine;
  pending: boolean;
  uiLanguage?: string;
  platform?: string;
  shortcuts?: ShortcutsSettings;
  silencePromptMinutes?: number | null;
  onDismissSilencePrompt?: () => void;
  onStop: () => void;
  onCaptureScreenshot?: () => void;
  onQuickAnnotate?: () => void;
  onToggleScreenPause?: () => void;
  onOpenPermissionSettings?: (kind: "microphone" | "screen_recording") => void;
}

function emptyWave(): number[] {
  return Array.from({ length: WAVE_SAMPLES }, () => 0);
}

function barHeightPercent(level: number): number {
  if (level <= 2) return 10;
  return Math.min(100, Math.round(14 + level * 0.86));
}

function Waveform({
  label,
  active,
  activeText,
  silentText,
  samples,
}: {
  label: string;
  active: boolean;
  activeText: string;
  silentText: string;
  samples: readonly number[];
}) {
  return (
    <li>
      <div className="track-head">
        <span className="track-name">{label}</span>
        <span className={`track-state${active ? " is-live" : ""}`}>
          {active ? activeText : silentText}{" "}
          <span className="track-state__ascii" aria-hidden="true">
            {renderAsciiLevelBadge(samples[samples.length - 1] ?? 0)}
          </span>
        </span>
      </div>
      <div
        className={`wave${active ? " is-live" : ""}`}
        role="img"
        aria-label={`${label}: ${active ? activeText : silentText}`}
      >
        {samples.map((level, index) => (
          <span
            key={index}
            className="wave-bar"
            style={{ height: `${barHeightPercent(level)}%` }}
          />
        ))}
      </div>
    </li>
  );
}

type SilenceAlert = "mic" | "sys" | "both" | null;

export function RecordingView({
  recording,
  transcriptionMode,
  asrEngine,
  pending,
  uiLanguage,
  platform,
  shortcuts,
  silencePromptMinutes = null,
  onDismissSilencePrompt,
  onStop,
  onCaptureScreenshot,
  onQuickAnnotate,
  onToggleScreenPause,
  onOpenPermissionSettings,
}: RecordingViewProps) {
  const s = getStrings(uiLanguage).recording;
  const isLive = transcriptionMode === "live";
  const [microphoneWave, setMicrophoneWave] = useState(emptyWave);
  const [systemWave, setSystemWave] = useState(emptyWave);
  const [silenceAlert, setSilenceAlert] = useState<SilenceAlert>(null);
  const [dismissedAlert, setDismissedAlert] = useState<SilenceAlert>(null);
  const [userScrolledUp, setUserScrolledUp] = useState(false);
  const [liveCopied, setLiveCopied] = useState(false);
  const [copiedTurnKey, setCopiedTurnKey] = useState<string | null>(null);
  const lastSampleRef = useRef<{
    elapsedMs: number;
    micSilentMs: number;
    sysSilentMs: number;
  }>({ elapsedMs: 0, micSilentMs: 0, sysSilentMs: 0 });
  const liveFeedRef = useRef<HTMLOListElement | null>(null);
  const userScrolledUpRef = useRef(false);
  const prevConvIdRef = useRef(recording.conversation_id);
  const [memoOpen, setMemoOpen] = useState(
    () => (recording.live_memo ?? "").trim().length > 0,
  );
  const [memoDraft, setMemoDraft] = useState(recording.live_memo ?? "");
  const [memoSavedAt, setMemoSavedAt] = useState<number | null>(null);
  const memoSaveTimerRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const turnCopyTimerRef = useRef<number | null>(null);
  const stoppingRef = useRef(false);
  const mountedRef = useRef(true);
  const memoFocusedRef = useRef(false);
  const memoInputRef = useRef<HTMLTextAreaElement | null>(null);
  const memoAutoOpenedRef = useRef((recording.live_memo ?? "").trim().length > 0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (memoSaveTimerRef.current !== null) {
        window.clearTimeout(memoSaveTimerRef.current);
      }
      if (focusTimerRef.current !== null) {
        window.clearTimeout(focusTimerRef.current);
      }
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      if (turnCopyTimerRef.current !== null) {
        window.clearTimeout(turnCopyTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!pending) {
      stoppingRef.current = false;
    }
  }, [pending]);

  useEffect(() => {
    if (!memoFocusedRef.current && typeof recording.live_memo === "string") {
      setMemoDraft((cur) =>
        cur === "" && recording.live_memo ? recording.live_memo : cur,
      );
      if (!memoAutoOpenedRef.current && recording.live_memo.trim().length > 0) {
        memoAutoOpenedRef.current = true;
        setMemoOpen(true);
      }
    }
  }, [recording.live_memo]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      if (e.code === "KeyM" || e.key.toLowerCase() === "m") {
        if (document.querySelector('[role="dialog"][aria-modal="true"]') !== null) {
          return;
        }
        e.preventDefault();
        setMemoOpen((open) => {
          const next = !open;
          if (next) {
            if (focusTimerRef.current !== null) {
              window.clearTimeout(focusTimerRef.current);
            }
            focusTimerRef.current = window.setTimeout(() => {
              focusTimerRef.current = null;
              memoInputRef.current?.focus();
            }, 0);
          }
          return next;
        });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const scheduleMemoSave = (text: string) => {
    if (memoSaveTimerRef.current !== null) {
      window.clearTimeout(memoSaveTimerRef.current);
    }
    memoSaveTimerRef.current = window.setTimeout(() => {
      memoSaveTimerRef.current = null;
      void Promise.resolve(saveLiveMemo(text))
        .then(() => {
          if (mountedRef.current) setMemoSavedAt(Date.now());
        })
        .catch(() => {});
    }, 400);
  };

  const handleAddBookmark = () => {
    const run = async () => {
      if (memoSaveTimerRef.current !== null) {
        window.clearTimeout(memoSaveTimerRef.current);
        memoSaveTimerRef.current = null;
        try {
          await Promise.resolve(saveLiveMemo(memoDraft));
        } catch {
          // Proceed with bookmark even if memo flush fails
        }
      }
      try {
        const res = await Promise.resolve(addLiveBookmark(s.bookmarkDefaultLabel));
        if (mountedRef.current && res?.memo) {
          setMemoDraft(res.memo);
          setMemoSavedAt(Date.now());
          setMemoOpen(true);
        }
      } catch {
        // Ignore transient bookmark errors
      }
    };
    void run();
  };

  const handleStopWithFlush = () => {
    if (pending || stoppingRef.current) return;
    stoppingRef.current = true;
    if (memoSaveTimerRef.current !== null) {
      window.clearTimeout(memoSaveTimerRef.current);
      memoSaveTimerRef.current = null;
      void Promise.resolve(saveLiveMemo(memoDraft))
        .catch(() => {})
        .finally(() => {
          onStop();
        });
      return;
    }
    onStop();
  };

  const handleCopyAllLive = () => {
    if (recording.live_turns.length === 0) return;
    const text = recording.live_turns
      .map((turn) => `[${formatMmSs(turn.start_ms)}] ${turn.speaker}: ${turn.text}`)
      .join("\n");
    void copyTextSafe(text).then((ok) => {
      if (!ok || !mountedRef.current) return;
      setLiveCopied(true);
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        if (mountedRef.current) setLiveCopied(false);
      }, 1_600);
    });
  };

  const handleCopyTurn = (turnKey: string, text: string) => {
    void copyTextSafe(text).then((ok) => {
      if (!ok || !mountedRef.current) return;
      setCopiedTurnKey(turnKey);
      if (turnCopyTimerRef.current !== null) {
        window.clearTimeout(turnCopyTimerRef.current);
      }
      turnCopyTimerRef.current = window.setTimeout(() => {
        turnCopyTimerRef.current = null;
        if (mountedRef.current) setCopiedTurnKey(null);
      }, 1_400);
    });
  };

  const handleJumpToLatest = () => {
    const el = liveFeedRef.current;
    userScrolledUpRef.current = false;
    setUserScrolledUp(false);
    if (el) el.scrollTop = el.scrollHeight;
  };

  useEffect(() => {
    if (prevConvIdRef.current === recording.conversation_id) return;
    prevConvIdRef.current = recording.conversation_id;
    setMicrophoneWave(emptyWave());
    setSystemWave(emptyWave());
    setSilenceAlert(null);
    setDismissedAlert(null);
    setMemoDraft(recording.live_memo ?? "");
    memoAutoOpenedRef.current = (recording.live_memo ?? "").trim().length > 0;
    setMemoOpen(memoAutoOpenedRef.current);
    setMemoSavedAt(null);
    lastSampleRef.current = { elapsedMs: 0, micSilentMs: 0, sysSilentMs: 0 };
    userScrolledUpRef.current = false;
    setUserScrolledUp(false);
    setLiveCopied(false);
    setCopiedTurnKey(null);
    stoppingRef.current = false;
  }, [recording.conversation_id, recording.live_memo]);

  useEffect(() => {
    setMicrophoneWave((prev) => [...prev.slice(1), recording.microphone_level]);
    setSystemWave((prev) => [...prev.slice(1), recording.system_level]);
  }, [recording.microphone_level, recording.system_level, recording.elapsed_ms]);

  useEffect(() => {
    const prev = lastSampleRef.current;
    const delta = Math.max(0, recording.elapsed_ms - prev.elapsedMs);
    if (recording.elapsed_ms < prev.elapsedMs) {
      lastSampleRef.current = {
        elapsedMs: recording.elapsed_ms,
        micSilentMs: 0,
        sysSilentMs: 0,
      };
      setSilenceAlert(null);
      setDismissedAlert(null);
      return;
    }
    const micSilent = recording.microphone_level <= 2;
    const sysSilent = recording.system_level <= 2;
    const micSilentMs = micSilent ? prev.micSilentMs + delta : 0;
    const sysSilentMs = sysSilent ? prev.sysSilentMs + delta : 0;
    lastSampleRef.current = {
      elapsedMs: recording.elapsed_ms,
      micSilentMs,
      sysSilentMs,
    };

    let nextAlert: SilenceAlert = null;
    if (
      micSilentMs >= BOTH_SILENCE_WARNING_MS &&
      sysSilentMs >= BOTH_SILENCE_WARNING_MS
    ) {
      nextAlert = "both";
    } else if (micSilentMs >= MIC_SILENCE_WARNING_MS) {
      nextAlert = "mic";
    } else if (sysSilentMs >= SYS_SILENCE_WARNING_MS) {
      nextAlert = "sys";
    }
    setSilenceAlert(nextAlert);
    setDismissedAlert((cur) => {
      if (cur === "mic" && !micSilent) return null;
      if (cur === "sys" && !sysSilent) return null;
      if (cur === "both" && (!micSilent || !sysSilent)) return null;
      return cur;
    });
  }, [
    recording.elapsed_ms,
    recording.microphone_level,
    recording.system_level,
  ]);

  const lastTurnText =
    recording.live_turns.length > 0
      ? recording.live_turns[recording.live_turns.length - 1].text
      : "";

  useEffect(() => {
    const el = liveFeedRef.current;
    if (!el || userScrolledUpRef.current) return;
    const sel = typeof window.getSelection === "function" ? window.getSelection() : null;
    if (sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)) {
      return;
    }
    el.scrollTop = el.scrollHeight;
  }, [recording.live_turns.length, lastTurnText]);

  const activeWarning =
    silenceAlert !== null && silenceAlert !== dismissedAlert
      ? silenceAlert
      : null;
  const warningText =
    activeWarning === "both"
      ? s.silenceWarningBoth
      : activeWarning === "mic"
        ? s.silenceWarningMic
        : activeWarning === "sys"
          ? s.silenceWarningSys
          : null;
  const permissionTarget: "microphone" | "screen_recording" | null =
    platform === "macos" && onOpenPermissionSettings
      ? activeWarning === "sys"
        ? "screen_recording"
        : activeWarning !== null
          ? "microphone"
          : null
      : null;

  const liveSuffix =
    transcriptionMode === "live"
      ? asrEngine === "universal"
        ? s.liveSuffixUniversal
        : asrEngine === "giga_am"
          ? s.liveSuffixGigaAm
          : s.liveSuffix
      : "";

  return (
    <section
      className={`screen screen--recording${isLive ? " screen--recording--live" : ""}`}
      aria-label={s.screenLabel}
    >
      <div className="recording-header">
        <p className="status-row">
          <span className="status-dot status-dot--live" aria-hidden="true" />
          <span>
            {s.status} {liveSuffix}
          </span>
        </p>
        <p className="timer">{formatMmSs(recording.elapsed_ms)}</p>
      </div>
      <ul className="track-list track-list--wave">
        <Waveform
          label={s.microphone}
          active={recording.microphone_active}
          activeText={s.active}
          silentText={s.silent}
          samples={microphoneWave}
        />
        <Waveform
          label={s.systemAudio}
          active={recording.system_active}
          activeText={s.active}
          silentText={s.silent}
          samples={systemWave}
        />
      </ul>

      {silencePromptMinutes !== null && silencePromptMinutes > 0 && (
        <div className="recording-watchdog recording-watchdog--silence" role="alert">
          <p className="recording-watchdog__text">
            {s.silencePromptText(silencePromptMinutes)}
          </p>
          <div className="recording-watchdog__actions">
            <button
              type="button"
              className="btn btn--primary btn--compact"
              onClick={handleStopWithFlush}
              disabled={pending}
            >
              <span>{s.silencePromptStop}</span>
            </button>
            {onDismissSilencePrompt && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={onDismissSilencePrompt}
              >
                <span>{s.silencePromptContinue}</span>
              </button>
            )}
          </div>
        </div>
      )}

      {warningText !== null && activeWarning !== null && (
        <div className="recording-watchdog" role="alert">
          <p className="recording-watchdog__text">{warningText}</p>
          <div className="recording-watchdog__actions">
            {permissionTarget !== null && onOpenPermissionSettings && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => onOpenPermissionSettings(permissionTarget)}
              >
                <span>{s.checkPermissions}</span>
              </button>
            )}
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => setDismissedAlert(activeWarning)}
            >
              <span>{s.dismissWarning}</span>
            </button>
          </div>
        </div>
      )}

      {isLive && (
        <div className="live-feed" aria-label={s.liveFeedLabel}>
          <div className="live-feed__header">
            <div className="live-feed__title-group">
              <span className="status-dot status-dot--live" aria-hidden="true" />
              <span>{s.liveFeedTitle}</span>
              {recording.live_turns.length > 0 && (
                <span className="live-feed__count">{recording.live_turns.length}</span>
              )}
            </div>
            <div className="live-feed__controls">
              {userScrolledUp && recording.live_turns.length > 0 && (
                <button
                  type="button"
                  className="btn btn--ghost btn--compact live-feed__copy-btn"
                  onClick={handleJumpToLatest}
                >
                  <span>{s.jumpToLatest}</span>
                </button>
              )}
              <button
                type="button"
                className="btn btn--ghost btn--compact live-feed__copy-btn"
                disabled={recording.live_turns.length === 0}
                onClick={handleCopyAllLive}
              >
                {liveCopied ? <IconCheck /> : <IconCopy />}
                <span>
                  {liveCopied ? s.copiedLiveTranscript : s.copyLiveTranscript}
                </span>
              </button>
            </div>
          </div>
          {recording.live_turns.length === 0 ? (
            <p className="live-feed__empty">{s.liveFeedEmpty}</p>
          ) : (
            <ol
              ref={liveFeedRef}
              className="live-feed__list"
              onScroll={(e) => {
                const el = e.currentTarget;
                const atBottom =
                  el.scrollHeight - el.scrollTop - el.clientHeight <= 24;
                userScrolledUpRef.current = !atBottom;
                setUserScrolledUp((prev) => (prev === !atBottom ? prev : !atBottom));
              }}
            >
              {recording.live_turns.map((turn, idx) => {
                const turnKey = `${turn.start_ms}-${idx}`;
                const isTurnCopied = copiedTurnKey === turnKey;
                return (
                  <li key={turnKey}>
                    <span className="turn-time">{formatMmSs(turn.start_ms)}</span>
                    <span
                      className={`turn-speaker ${
                        turn.track === "microphone"
                          ? "turn-speaker--mic"
                          : "turn-speaker--sys"
                      }`}
                    >
                      {turn.speaker}
                    </span>
                    <span className="live-feed__text">{turn.text}</span>
                    <button
                      type="button"
                      className={`live-feed__turn-copy${isTurnCopied ? " is-copied" : ""}`}
                      aria-label={s.copyTurnLabel}
                      title={s.copyTurnLabel}
                      onClick={() => handleCopyTurn(turnKey, turn.text)}
                    >
                      {isTurnCopied ? <IconCheck /> : <IconCopy />}
                    </button>
                  </li>
                );
              })}
            </ol>
          )}
        </div>
      )}

      {recording.screen_capture && recording.screen_capture.mode !== "off" && (
        <div className="recording-screen-bar">
          <div className="recording-screen-bar__status">
            <span
              className={`status-dot ${
                recording.screen_capture.paused
                  ? ""
                  : recording.screen_capture.excluded_app_active
                    ? "status-dot--warn"
                    : "status-dot--live"
              }`}
              aria-hidden="true"
            />
            <span>
              {recording.screen_capture.paused
                ? s.screenPaused
                : recording.screen_capture.excluded_app_active
                  ? s.screenExcluded
                  : s.screenActive}
            </span>
            <span className="recording-screen-bar__count">
              {s.screenCount(recording.screen_capture.captured_count)}
            </span>
            {recording.screen_capture.last_error && (
              <span className="recording-screen-bar__error" role="status">
                {recording.screen_capture.last_error}
              </span>
            )}
          </div>
          <div className="recording-screen-bar__actions">
            {(() => {
              const isMac = platform === "macos";
              const sc = shortcuts ?? DEFAULT_SHORTCUTS_SETTINGS;
              const snapHint = formatShortcutKeys(sc.quick_screenshot, isMac).join("+");
              const annHint = formatShortcutKeys(sc.quick_annotate, isMac).join("+");
              const pauseHint = formatShortcutKeys(sc.toggle_screen_pause, isMac).join("+");
              return (
                <>
                  {onCaptureScreenshot && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={onCaptureScreenshot}
                      title={snapHint}
                    >
                      <IconCamera />
                      <span>{s.snapBtn}</span>
                    </button>
                  )}
                  {onQuickAnnotate && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={onQuickAnnotate}
                      title={annHint}
                    >
                      <span>{s.annotateBtn}</span>
                    </button>
                  )}
                  {onToggleScreenPause && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={onToggleScreenPause}
                      title={pauseHint}
                    >
                      <span>
                        {recording.screen_capture.paused
                          ? s.resumeScreenBtn
                          : s.pauseScreenBtn}
                      </span>
                    </button>
                  )}
                </>
              );
            })()}
          </div>
        </div>
      )}

      <div className={`live-memo${memoOpen ? " is-open" : ""}`}>
        <div className="live-memo__bar">
          <button
            type="button"
            className="btn btn--ghost btn--compact live-memo__toggle"
            aria-expanded={memoOpen}
            onClick={() => setMemoOpen((prev) => !prev)}
          >
            <span>{s.liveMemoTitle}</span>
            {memoDraft.trim().length > 0 && (
              <span className="status-dot status-dot--live" aria-hidden="true" />
            )}
            <kbd className="live-memo__kbd">{platform === "macos" ? "⌘M" : "Ctrl+M"}</kbd>
          </button>
          <div className="live-memo__actions">
            {memoSavedAt !== null && (
              <span className="live-memo__saved">{s.liveMemoSaved}</span>
            )}
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={handleAddBookmark}
            >
              <span>
                {s.bookmarkBtn} [{formatMmSs(recording.elapsed_ms)}]
              </span>
            </button>
          </div>
        </div>
        {memoOpen && (
          <textarea
            ref={memoInputRef}
            className="live-memo__input"
            aria-label={s.liveMemoTitle}
            placeholder={s.liveMemoPlaceholder}
            value={memoDraft}
            onFocus={() => {
              memoFocusedRef.current = true;
            }}
            onBlur={() => {
              memoFocusedRef.current = false;
              if (memoSaveTimerRef.current !== null) {
                window.clearTimeout(memoSaveTimerRef.current);
                memoSaveTimerRef.current = null;
                void Promise.resolve(saveLiveMemo(memoDraft)).catch(() => {});
              }
            }}
            onChange={(e) => {
              const next = e.currentTarget.value;
              setMemoDraft(next);
              scheduleMemoSave(next);
            }}
          />
        )}
      </div>

      <div className="actions">
        <button
          type="button"
          className="btn btn--stop btn--with-icon"
          onClick={handleStopWithFlush}
          disabled={pending}
        >
          <span className="btn__icon btn__icon--stop" aria-hidden="true">
            <IconStop />
          </span>
          <span>{s.stop}</span>
        </button>
      </div>
    </section>
  );
}
