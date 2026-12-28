import { useEffect, useRef, useState } from "react";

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
import { IconCamera, IconStop } from "./icons";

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
  onStop,
  onCaptureScreenshot,
  onQuickAnnotate,
  onToggleScreenPause,
  onOpenPermissionSettings,
}: RecordingViewProps) {
  const s = getStrings(uiLanguage).recording;
  const [microphoneWave, setMicrophoneWave] = useState(emptyWave);
  const [systemWave, setSystemWave] = useState(emptyWave);
  const [silenceAlert, setSilenceAlert] = useState<SilenceAlert>(null);
  const [dismissedAlert, setDismissedAlert] = useState<SilenceAlert>(null);
  const lastSampleRef = useRef<{
    elapsedMs: number;
    micSilentMs: number;
    sysSilentMs: number;
  }>({ elapsedMs: 0, micSilentMs: 0, sysSilentMs: 0 });
  const liveFeedRef = useRef<HTMLOListElement | null>(null);
  const userScrolledUpRef = useRef(false);
  const prevConvIdRef = useRef(recording.conversation_id);

  useEffect(() => {
    if (prevConvIdRef.current === recording.conversation_id) return;
    prevConvIdRef.current = recording.conversation_id;
    setMicrophoneWave(emptyWave());
    setSystemWave(emptyWave());
    setSilenceAlert(null);
    setDismissedAlert(null);
    lastSampleRef.current = { elapsedMs: 0, micSilentMs: 0, sysSilentMs: 0 };
    userScrolledUpRef.current = false;
  }, [recording.conversation_id]);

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
    <section className="screen screen--recording" aria-label={s.screenLabel}>
      <p className="status-row">
        <span className="status-dot status-dot--live" aria-hidden="true" />
        <span>
          {s.status} {liveSuffix}
        </span>
      </p>
      <p className="timer">
        {formatMmSs(recording.elapsed_ms)}
      </p>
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

      {transcriptionMode === "live" && (
        <div className="live-feed" aria-label={s.liveFeedLabel}>
          <div className="live-feed__header">
            <span className="status-dot status-dot--live" aria-hidden="true" />
            <span>{s.liveFeedTitle}</span>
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
              }}
            >
              {recording.live_turns.map((turn, idx) => (
                <li key={`${turn.start_ms}-${idx}`}>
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
                </li>
              ))}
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

      <div className="actions">
        <button
          type="button"
          className="btn btn--stop btn--with-icon"
          onClick={onStop}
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
