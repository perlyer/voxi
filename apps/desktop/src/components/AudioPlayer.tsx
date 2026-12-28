import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import { createPortal } from "react-dom";

import { getDemoPreset } from "../demo";
import { getStrings } from "../i18n";
import {
  audioTrackUrl,
  formatMmSs,
  screenshotImageUrl,
  type AudioTracksAvailability,
  type ScreenshotEntry,
  type TranscriptTurn,
} from "../model";
import { IconPause, IconPlay } from "./icons";

export interface SeekRequest {
  ms: number;
  autoplay: boolean;
  seq: number;
}

export interface AudioPlayerProps {
  conversationId: string;
  audioBaseUrl: string | null;
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  turns?: readonly TranscriptTurn[];
  screenshots?: readonly ScreenshotEntry[];
  seekRequest: SeekRequest | null;
  uiLanguage?: string;
  keyboardEnabled?: boolean;
  onTimeChange?: (ms: number, playing: boolean) => void;
  onSelectScreenshot?: (screenshot: ScreenshotEntry) => void;
}

const PLAYER_SPEED_KEY = "voxi.player_speed";
const PLAYER_POSITIONS_KEY = "voxi.player_positions";
const LONG_CALL_RESUME_MIN_MS = 60_000;

function readSavedSpeedIdx(): number {
  try {
    const raw = window.localStorage.getItem(PLAYER_SPEED_KEY);
    if (!raw) return 0;
    const speed = Number(raw);
    const idx = SPEEDS.indexOf(speed as (typeof SPEEDS)[number]);
    return idx >= 0 ? idx : 0;
  } catch {
    return 0;
  }
}

function writeSavedSpeedIdx(idx: number): void {
  try {
    const speed = SPEEDS[idx];
    if (speed) {
      window.localStorage.setItem(PLAYER_SPEED_KEY, String(speed));
    }
  } catch {
    // Ignore storage failures.
  }
}

function readPositionsMap(): Record<string, { ms: number; at: number }> {
  try {
    const raw = window.localStorage.getItem(PLAYER_POSITIONS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return typeof parsed === "object" && parsed !== null ? parsed : {};
  } catch {
    return {};
  }
}

function readSavedPositionMs(conversationId: string, durationMs: number): number {
  if (durationMs < LONG_CALL_RESUME_MIN_MS) return 0;
  const entry = readPositionsMap()[conversationId];
  if (!entry || typeof entry.ms !== "number") return 0;
  if (entry.ms <= 2_000 || entry.ms >= durationMs - 3_000) return 0;
  return entry.ms;
}

function writeSavedPositionMs(
  conversationId: string,
  ms: number,
  durationMs: number,
): void {
  if (!conversationId || durationMs < LONG_CALL_RESUME_MIN_MS) return;
  try {
    const map = readPositionsMap();
    if (ms <= 2_000 || ms >= durationMs - 3_000) {
      if (!(conversationId in map)) return;
      delete map[conversationId];
    } else {
      map[conversationId] = { ms: Math.round(ms), at: Date.now() };
      const entries = Object.entries(map).sort((a, b) => b[1].at - a[1].at);
      if (entries.length > 50) {
        for (const [oldId] of entries.slice(50)) {
          delete map[oldId];
        }
      }
    }
    window.localStorage.setItem(PLAYER_POSITIONS_KEY, JSON.stringify(map));
  } catch {
    // Ignore storage failures.
  }
}

const SPEEDS = [1, 1.25, 1.5, 2] as const;
const WAVE_BAR_COUNT = 64;

type WaveSpeaker = "you" | "other" | "neutral";

interface WaveBar {
  height: number;
  speaker: WaveSpeaker;
}

function hashBarUnit(seed: string, index: number): number {
  let hash = 2166136261 ^ index;
  for (let i = 0; i < seed.length; i += 1) {
    hash ^= seed.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  hash ^= index * 2654435761;
  return ((hash >>> 0) % 1000) / 1000;
}

function turnSpeaker(turn: TranscriptTurn): "you" | "other" {
  const sp = turn.speaker.trim().toLowerCase();
  if (turn.track === "microphone" || sp === "you" || sp === "я") {
    return "you";
  }
  return "other";
}

function buildWaveformBars(
  turns: readonly TranscriptTurn[],
  durationMs: number,
  seed: string,
  isDemo: boolean,
  count = WAVE_BAR_COUNT,
): WaveBar[] {
  if (turns.length === 0) {
    return Array.from({ length: count }, (_, i) => {
      const wave = 0.5 + 0.5 * Math.sin(i * 0.42 + seed.length * 0.3);
      const jitter = hashBarUnit(seed, i);
      return {
        height: Math.round(24 + wave * 34 + jitter * 24),
        speaker: "neutral" as const,
      };
    });
  }

  const maxTurnEnd = Math.max(
    1,
    ...turns.map((turn) => Math.max(turn.end_ms, turn.start_ms + 500)),
  );
  const useScaledTimeline = isDemo && maxTurnEnd < durationMs * 0.2;
  const timelineTotal = useScaledTimeline
    ? maxTurnEnd
    : Math.max(durationMs, maxTurnEnd, 1000);
  const binMs = timelineTotal / count;

  return Array.from({ length: count }, (_, i) => {
    const binStart = i * binMs;
    const binEnd = (i + 1) * binMs;
    let micMs = 0;
    let sysMs = 0;
    let textLen = 0;
    let firstStart = 0;

    for (const turn of turns) {
      if (turn.end_ms <= binStart || turn.start_ms >= binEnd) continue;
      const overlap = Math.max(
        0,
        Math.min(turn.end_ms, binEnd) - Math.max(turn.start_ms, binStart),
      );
      if (overlap <= 0) continue;
      if (turnSpeaker(turn) === "you") {
        micMs += overlap;
      } else {
        sysMs += overlap;
      }
      textLen += turn.text.length;
      if (firstStart === 0) firstStart = turn.start_ms;
    }

    const jitter = hashBarUnit(seed, i);
    if (micMs === 0 && sysMs === 0) {
      return {
        height: Math.round(16 + jitter * 8),
        speaker: "neutral",
      };
    }

    const density = Math.min(1, (micMs + sysMs) / Math.max(1, binMs));
    const densityBoost = Math.min(20, Math.round(textLen / 12));
    const cadence = 0.5 + 0.5 * Math.sin(i * 0.85 + firstStart * 0.001);
    return {
      height: Math.min(
        96,
        Math.round(36 + density * 24 + jitter * 18 + cadence * 12 + densityBoost),
      ),
      speaker: micMs >= sysMs ? "you" : "other",
    };
  });
}

function createSilentWavBlobUrl(durationSec = 2): string | null {
  if (typeof URL === "undefined" || typeof URL.createObjectURL !== "function") {
    return null;
  }
  const sampleRate = 8000;
  const numSamples = sampleRate * durationSec;
  const byteLength = 44 + numSamples * 2;
  const buf = new ArrayBuffer(byteLength);
  const view = new DataView(buf);
  const writeStr = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i += 1) {
      view.setUint8(offset + i, s.charCodeAt(i));
    }
  };
  writeStr(0, "RIFF");
  view.setUint32(4, byteLength - 8, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, numSamples * 2, true);
  return URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
}

function TrackEqualizer({
  live,
  muted,
}: {
  live: boolean;
  muted: boolean;
}) {
  return (
    <span
      className={`audio-eq${live ? " is-live" : ""}${muted ? " is-muted" : ""}`}
      aria-hidden="true"
    >
      <span />
      <span />
      <span />
    </span>
  );
}

export function AudioPlayer({
  conversationId,
  audioBaseUrl,
  audioTracks,
  durationMs,
  turns = [],
  screenshots = [],
  seekRequest,
  uiLanguage,
  keyboardEnabled = true,
  onTimeChange,
  onSelectScreenshot,
}: AudioPlayerProps) {
  const s = getStrings(uiLanguage).transcript;
  const isDemo = getDemoPreset() !== null;
  const micRef = useRef<HTMLAudioElement>(null);
  const sysRef = useRef<HTMLAudioElement>(null);
  const waveRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLSpanElement>(null);
  const lastRafCommitRef = useRef(0);
  const draggingRef = useRef(false);
  const wantPlayingRef = useRef(false);
  const playTokenRef = useRef(0);
  const retriedRef = useRef<{ mic: boolean; sys: boolean }>({ mic: false, sys: false });
  const retryTimersRef = useRef<{ mic: number | null; sys: number | null }>({
    mic: null,
    sys: null,
  });
  const prevConvIdRef = useRef(conversationId);
  const lastAppliedSeekSeqRef = useRef<number | null>(null);
  const lastReportedTimeRef = useRef<{ ms: number; playing: boolean; at: number }>({
    ms: -1,
    playing: false,
    at: 0,
  });
  const [initialResumeMs] = useState<number>(
    () => seekRequest?.ms ?? readSavedPositionMs(conversationId, durationMs),
  );
  const lastSavedPosAtRef = useRef(0);
  const currentMsRef = useRef(initialResumeMs);
  const pendingMediaSeekRef = useRef<{ sec: number; autoplay: boolean } | null>(
    seekRequest
      ? { sec: Math.max(0, seekRequest.ms / 1000), autoplay: seekRequest.autoplay }
      : initialResumeMs > 0
        ? { sec: initialResumeMs / 1000, autoplay: false }
        : null,
  );

  const [playing, setPlaying] = useState(false);
  const [currentMs, setCurrentMs] = useState(() => initialResumeMs);
  currentMsRef.current = currentMs;
  const [mediaDurationMs, setMediaDurationMs] = useState(durationMs);
  const [micMuted, setMicMuted] = useState(false);
  const [sysMuted, setSysMuted] = useState(false);
  const [hoveredShot, setHoveredShot] = useState<{
    id: string;
    url: string;
    timestampMs: number;
    left: number;
    top?: number;
    bottom?: number;
  } | null>(null);
  const [speedIdx, setSpeedIdx] = useState(readSavedSpeedIdx);
  const [micReady, setMicReady] = useState(!audioTracks.microphone);
  const [sysReady, setSysReady] = useState(!audioTracks.system);
  const [micError, setMicError] = useState(false);
  const [sysError, setSysError] = useState(false);
  const [isDragging, setIsDragging] = useState(false);
  const [hoverRatio, setHoverRatio] = useState<number | null>(null);
  const [demoBlobUrl, setDemoBlobUrl] = useState<string | null>(null);

  const speed = SPEEDS[speedIdx];

  useEffect(() => {
    if (!isDemo) {
      setDemoBlobUrl(null);
      return;
    }
    const url = createSilentWavBlobUrl(
      Math.max(2, Math.min(60, Math.ceil(durationMs / 1000))),
    );
    setDemoBlobUrl(url);
    return () => {
      if (url && typeof URL.revokeObjectURL === "function") {
        URL.revokeObjectURL(url);
      }
    };
  }, [isDemo, durationMs]);

  const micSrc = audioTracks.microphone
    ? (demoBlobUrl ?? audioTrackUrl(audioBaseUrl, conversationId, "microphone"))
    : undefined;
  const sysSrc = audioTracks.system
    ? (demoBlobUrl ?? audioTrackUrl(audioBaseUrl, conversationId, "system"))
    : undefined;

  const getActiveElements = useCallback((): HTMLAudioElement[] => {
    const els: HTMLAudioElement[] = [];
    if (audioTracks.microphone && micRef.current) els.push(micRef.current);
    if (audioTracks.system && sysRef.current) els.push(sysRef.current);
    return els;
  }, [audioTracks.microphone, audioTracks.system]);

  const effectiveDurationMs = Math.max(mediaDurationMs, durationMs);
  const effectiveDurationRef = useRef(effectiveDurationMs);
  effectiveDurationRef.current = effectiveDurationMs;

  const pauseAll = useCallback(() => {
    playTokenRef.current += 1;
    wantPlayingRef.current = false;
    for (const el of getActiveElements()) {
      el.pause?.();
    }
    writeSavedPositionMs(
      conversationId,
      currentMsRef.current,
      effectiveDurationRef.current,
    );
    setPlaying(false);
  }, [getActiveElements, conversationId]);

  const playAll = useCallback(async () => {
    const els = getActiveElements();
    if (els.length === 0) return;
    const token = ++playTokenRef.current;
    wantPlayingRef.current = true;
    setMicError(false);
    setSysError(false);
    retriedRef.current = { mic: false, sys: false };
    const atEnd =
      effectiveDurationMs > 0 && currentMs >= effectiveDurationMs - 150;
    const startMs = atEnd ? 0 : currentMs;
    if (atEnd) {
      setCurrentMs(0);
    }
    const targetSec = Math.max(0, startMs / 1000);
    for (const el of els) {
      if (el.error) {
        try {
          el.load?.();
        } catch {
          // Ignore load errors in jsdom.
        }
      }
      if (
        el.readyState >= 1 &&
        Number.isFinite(el.currentTime) &&
        Math.abs(el.currentTime - targetSec) > 0.2
      ) {
        try {
          el.currentTime = targetSec;
        } catch {
          // Ignore seek before metadata is loaded.
        }
      }
      el.playbackRate = speed;
    }
    const results = await Promise.allSettled(
      els.map((el) => {
        const res = el.play?.();
        return res instanceof Promise ? res : Promise.resolve();
      }),
    );
    if (token !== playTokenRef.current || !wantPlayingRef.current) {
      for (const el of els) {
        el.pause?.();
      }
      return;
    }
    const anyPlayed = results.some((r) => r.status === "fulfilled");
    setPlaying(anyPlayed);
    if (!anyPlayed) {
      wantPlayingRef.current = false;
      if (audioTracks.microphone) setMicError(true);
      if (audioTracks.system) setSysError(true);
    }
  }, [
    audioTracks.microphone,
    audioTracks.system,
    getActiveElements,
    currentMs,
    effectiveDurationMs,
    speed,
  ]);

  const seekTo = useCallback(
    async (ms: number, autoplay: boolean) => {
      const token = ++playTokenRef.current;
      const total = Math.max(mediaDurationMs, durationMs);
      const clampedMs = Math.max(0, total > 0 ? Math.min(ms, total) : ms);
      setCurrentMs(clampedMs);
      if (autoplay) {
        wantPlayingRef.current = true;
      }
      const sec = clampedMs / 1000;
      const els = getActiveElements();
      const allReady = els.length > 0 && els.every((el) => el.readyState >= 1);
      pendingMediaSeekRef.current = allReady ? null : { sec, autoplay };

      for (const el of els) {
        if (el.readyState >= 1) {
          try {
            el.currentTime = sec;
          } catch {
            // Safe before metadata ready.
          }
        }
        el.playbackRate = speed;
      }
      if (autoplay && els.length > 0) {
        const results = await Promise.allSettled(
          els.map((el) => {
            const res = el.play?.();
            return res instanceof Promise ? res : Promise.resolve();
          }),
        );
        if (token !== playTokenRef.current || !wantPlayingRef.current) {
          for (const el of els) {
            el.pause?.();
          }
          return;
        }
        setPlaying(results.some((r) => r.status === "fulfilled"));
      }
    },
    [durationMs, mediaDurationMs, getActiveElements, speed],
  );

  const clearRetryTimers = useCallback(() => {
    if (retryTimersRef.current.mic !== null) {
      window.clearTimeout(retryTimersRef.current.mic);
      retryTimersRef.current.mic = null;
    }
    if (retryTimersRef.current.sys !== null) {
      window.clearTimeout(retryTimersRef.current.sys);
      retryTimersRef.current.sys = null;
    }
  }, []);

  useEffect(() => clearRetryTimers, [clearRetryTimers]);

  useEffect(() => {
    const micEl = micRef.current;
    const sysEl = sysRef.current;
    const convId = conversationId;
    return () => {
      wantPlayingRef.current = false;
      writeSavedPositionMs(convId, currentMsRef.current, effectiveDurationRef.current);
      if (micEl && !micEl.paused) micEl.pause?.();
      if (sysEl && !sysEl.paused) sysEl.pause?.();
    };
  }, [micSrc, sysSrc, conversationId]);

  // Reset state cleanly only when switching to another conversation.
  useEffect(() => {
    if (prevConvIdRef.current === conversationId) return;
    prevConvIdRef.current = conversationId;
    playTokenRef.current += 1;
    clearRetryTimers();
    wantPlayingRef.current = false;
    lastAppliedSeekSeqRef.current = null;
    retriedRef.current = { mic: false, sys: false };
    const resumedMs = seekRequest?.ms ?? readSavedPositionMs(conversationId, durationMs);
    pendingMediaSeekRef.current = seekRequest
      ? { sec: Math.max(0, seekRequest.ms / 1000), autoplay: seekRequest.autoplay }
      : resumedMs > 0
        ? { sec: resumedMs / 1000, autoplay: false }
        : null;
    setPlaying(false);
    setCurrentMs(resumedMs);
    setMediaDurationMs(durationMs);
    setMicReady(!audioTracks.microphone);
    setSysReady(!audioTracks.system);
    setMicError(false);
    setSysError(false);
    setHoverRatio(null);
    setIsDragging(false);
    draggingRef.current = false;
    for (const el of getActiveElements()) {
      el.pause?.();
    }
  }, [
    audioTracks.microphone,
    audioTracks.system,
    clearRetryTimers,
    conversationId,
    durationMs,
    getActiveElements,
    seekRequest,
  ]);

  // Apply mute & speed properties directly to underlying audio nodes.
  useEffect(() => {
    if (micRef.current) {
      micRef.current.muted = micMuted;
      micRef.current.playbackRate = speed;
    }
    if (sysRef.current) {
      sysRef.current.muted = sysMuted;
      sysRef.current.playbackRate = speed;
    }
  }, [micMuted, sysMuted, speed, micSrc, sysSrc]);

  useEffect(() => {
    if (!seekRequest) return;
    if (lastAppliedSeekSeqRef.current === seekRequest.seq) return;
    lastAppliedSeekSeqRef.current = seekRequest.seq;
    void seekTo(seekRequest.ms, seekRequest.autoplay);
  }, [seekRequest, seekTo]);

  useEffect(() => {
    const now = Date.now();
    if (
      playing &&
      effectiveDurationMs >= LONG_CALL_RESUME_MIN_MS &&
      now - lastSavedPosAtRef.current >= 2_000
    ) {
      lastSavedPosAtRef.current = now;
      writeSavedPositionMs(conversationId, currentMs, effectiveDurationMs);
    }
    if (!onTimeChange) return;
    const prev = lastReportedTimeRef.current;
    const playingChanged = prev.playing !== playing;
    const jumped = Math.abs(currentMs - prev.ms) > 1000;
    if (!playing || playingChanged || jumped || now - prev.at >= 250) {
      lastReportedTimeRef.current = { ms: currentMs, playing, at: now };
      onTimeChange(currentMs, playing);
    }
  }, [currentMs, playing, onTimeChange, conversationId, effectiveDurationMs]);

  const shortcutRef = useRef({
    playing,
    currentMs,
    playAll,
    pauseAll,
    seekTo,
  });
  shortcutRef.current = { playing, currentMs, playAll, pauseAll, seekTo };

  useEffect(() => {
    if (!keyboardEnabled || (!micSrc && !sysSrc)) return;
    const onWindowKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]') !== null) {
        return;
      }
      const target = e.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.tagName === "BUTTON" ||
          target.tagName === "A" ||
          target.isContentEditable ||
          target.closest(
            '[role="dialog"], [role="menu"], [role="listbox"], [role="slider"], [role="tab"], [role="combobox"], [role="switch"]',
          ) !== null)
      ) {
        return;
      }
      if (e.key === " ") {
        e.preventDefault();
        if (shortcutRef.current.playing) {
          shortcutRef.current.pauseAll();
        } else {
          void shortcutRef.current.playAll();
        }
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        void shortcutRef.current.seekTo(
          shortcutRef.current.currentMs - 5_000,
          shortcutRef.current.playing,
        );
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        void shortcutRef.current.seekTo(
          shortcutRef.current.currentMs + 5_000,
          shortcutRef.current.playing,
        );
      }
    };
    window.addEventListener("keydown", onWindowKeyDown);
    return () => window.removeEventListener("keydown", onWindowKeyDown);
  }, [keyboardEnabled, micSrc, sysSrc]);

  const safeSliderMax = Math.max(1000, effectiveDurationMs);
  const progressRatio =
    effectiveDurationMs > 0
      ? Math.max(0, Math.min(1, currentMs / effectiveDurationMs))
      : 0;
  const progressPct = progressRatio * 100;
  const playheadIdx = Math.min(
    WAVE_BAR_COUNT - 1,
    Math.floor(progressRatio * WAVE_BAR_COUNT),
  );
  const micLiveForMaster =
    audioTracks.microphone &&
    !micError &&
    !(micRef.current?.ended && sysRef.current && !sysRef.current.ended && !sysError);
  const masterTrack = micLiveForMaster ? "mic" : "sys";

  useEffect(() => {
    if (!playing || typeof requestAnimationFrame !== "function") return;
    let rafId = 0;
    const tick = (now: number) => {
      const mic = micRef.current;
      const sys = sysRef.current;
      const activeMaster =
        audioTracks.microphone && !micError && mic && !mic.ended
          ? mic
          : audioTracks.system && !sysError && sys && !sys.ended
            ? sys
            : masterTrack === "mic"
              ? mic
              : sys;
      if (
        !draggingRef.current &&
        activeMaster &&
        !activeMaster.paused &&
        (pendingMediaSeekRef.current === null || activeMaster.readyState >= 1)
      ) {
        const nextMs = Math.round((activeMaster.currentTime || 0) * 1000);
        const dur = effectiveDurationRef.current;
        if (headRef.current && dur > 0) {
          const pct = Math.max(0, Math.min(100, (nextMs / dur) * 100));
          headRef.current.style.left = `${pct.toFixed(3)}%`;
        }
        if (waveRef.current && dur > 0) {
          const pct = Math.max(0, Math.min(100, (nextMs / dur) * 100));
          waveRef.current.style.setProperty("--playhead-pct", `${pct.toFixed(3)}%`);
        }
        if (now - lastRafCommitRef.current >= 150) {
          lastRafCommitRef.current = now;
          setCurrentMs((prev) => (prev === nextMs ? prev : nextMs));
        }
      }
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [playing, masterTrack, audioTracks.microphone, audioTracks.system, micError, sysError]);

  const waveBars = useMemo(
    () => buildWaveformBars(turns, effectiveDurationMs, conversationId, isDemo),
    [turns, effectiveDurationMs, conversationId, isDemo],
  );

  const handleTimeUpdate = (source: "mic" | "sys") => {
    if (draggingRef.current) return;
    if (source !== masterTrack) return;
    const master = source === "mic" ? micRef.current : sysRef.current;
    const secondary = source === "mic" ? sysRef.current : micRef.current;
    if (!master) return;
    if (pendingMediaSeekRef.current === null || master.readyState >= 1) {
      const nextMs = Math.round((master.currentTime || 0) * 1000);
      setCurrentMs(nextMs);
    }
    if (
      wantPlayingRef.current &&
      secondary &&
      secondary.readyState >= 1 &&
      !secondary.ended &&
      !secondary.error
    ) {
      if (secondary.paused) {
        try {
          secondary.currentTime = master.currentTime;
        } catch {
          // Ignore transient seek errors.
        }
        secondary.playbackRate = speed;
        void Promise.resolve(secondary.play?.()).catch(() => {});
      } else if (Math.abs((secondary.currentTime || 0) - (master.currentTime || 0)) > 0.18) {
        try {
          secondary.currentTime = master.currentTime;
        } catch {
          // Ignore transient seek errors.
        }
      }
    }
  };

  const handleTrackReady = (track: "mic" | "sys") => {
    const el = track === "mic" ? micRef.current : sysRef.current;
    const sibling = track === "mic" ? sysRef.current : micRef.current;
    if (track === "mic") {
      setMicReady(true);
      setMicError(false);
    } else {
      setSysReady(true);
      setSysError(false);
    }
    const candidates = [micRef.current?.duration ?? 0, sysRef.current?.duration ?? 0]
      .filter((d) => Number.isFinite(d) && d > 0)
      .map((d) => Math.round(d * 1000));
    if (candidates.length > 0 && !isDemo) {
      setMediaDurationMs(Math.max(...candidates, durationMs));
    }

    const pending = pendingMediaSeekRef.current;
    if (pending && el) {
      if (el.readyState >= 1) {
        try {
          el.currentTime = pending.sec;
        } catch {
          // Ignore transient seek errors.
        }
      }
      el.playbackRate = speed;
      const els = getActiveElements();
      if (els.length > 0 && els.every((item) => item.readyState >= 1)) {
        pendingMediaSeekRef.current = null;
      }
    }

    // Late-join: if playback is already wanted/running and this track just loaded, sync & start it.
    if (el && (wantPlayingRef.current || pending?.autoplay) && el.paused && !el.ended) {
      const targetSec =
        sibling && !sibling.paused && Number.isFinite(sibling.currentTime)
          ? sibling.currentTime
          : (pending?.sec ?? Math.max(0, currentMs / 1000));
      if (Math.abs((el.currentTime || 0) - targetSec) > 0.15) {
        try {
          el.currentTime = targetSec;
        } catch {
          // Ignore transient seek errors.
        }
      }
      el.playbackRate = speed;
      void Promise.resolve(el.play?.())
        .then(() => {
          if (wantPlayingRef.current) {
            setPlaying(true);
          }
        })
        .catch(() => {});
    }
  };

  const handleTrackError = (track: "mic" | "sys") => {
    const el = track === "mic" ? micRef.current : sysRef.current;
    if (!isDemo && el && !retriedRef.current[track]) {
      retriedRef.current[track] = true;
      if (retryTimersRef.current[track] !== null) {
        window.clearTimeout(retryTimersRef.current[track]);
      }
      retryTimersRef.current[track] = window.setTimeout(() => {
        retryTimersRef.current[track] = null;
        el.load?.();
      }, 700);
      return;
    }
    if (track === "mic") {
      setMicError(true);
    } else {
      setSysError(true);
    }
  };

  const ratioFromClientX = (clientX: number): number => {
    const el = waveRef.current;
    if (!el) return 0;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
  };

  const handleWavePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    draggingRef.current = true;
    setIsDragging(true);
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // jsdom does not implement setPointerCapture.
    }
    const ratio = ratioFromClientX(e.clientX);
    setHoverRatio(ratio);
    void seekTo(Math.round(ratio * safeSliderMax), playing);
  };

  const handleWavePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const ratio = ratioFromClientX(e.clientX);
    setHoverRatio(ratio);
    if (draggingRef.current) {
      const total = Math.max(mediaDurationMs, durationMs);
      const rawMs = Math.round(ratio * safeSliderMax);
      const clampedMs = Math.max(0, total > 0 ? Math.min(rawMs, total) : rawMs);
      setCurrentMs(clampedMs);
      const sec = clampedMs / 1000;
      for (const el of getActiveElements()) {
        if (el.readyState >= 1) {
          try {
            el.currentTime = sec;
          } catch {
            // Safe before metadata ready.
          }
        }
      }
    }
  };

  const handleWavePointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setIsDragging(false);
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore if pointer capture wasn't active.
    }
  };

  const handleWaveKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      e.stopPropagation();
      void seekTo(currentMs - 5_000, playing);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      void seekTo(currentMs + 5_000, playing);
    } else if (e.key === "Home") {
      e.preventDefault();
      e.stopPropagation();
      void seekTo(0, playing);
    } else if (e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      void seekTo(safeSliderMax, playing);
    } else if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      if (playing) {
        pauseAll();
      } else {
        void playAll();
      }
    }
  };

  const handleTrackEnded = () => {
    const mic = audioTracks.microphone ? micRef.current : null;
    const sys = audioTracks.system ? sysRef.current : null;
    const micDone = !mic || mic.ended || mic.paused || micError;
    const sysDone = !sys || sys.ended || sys.paused || sysError;
    if (micDone && sysDone) {
      wantPlayingRef.current = false;
      writeSavedPositionMs(conversationId, 0, effectiveDurationMs);
      setPlaying(false);
      setCurrentMs(effectiveDurationMs);
    }
  };

  useEffect(() => {
    if (!hoveredShot) return;
    const dismiss = () => setHoveredShot(null);
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    return () => {
      window.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("resize", dismiss);
    };
  }, [hoveredShot]);

  const hoverPct = hoverRatio !== null ? hoverRatio * 100 : null;
  const hoverBarIdx =
    hoverRatio !== null
      ? Math.min(WAVE_BAR_COUNT - 1, Math.floor(hoverRatio * WAVE_BAR_COUNT))
      : null;
  const hoverSpeaker =
    hoverBarIdx !== null ? waveBars[hoverBarIdx]?.speaker ?? "neutral" : "neutral";
  const hoverMs = hoverRatio !== null ? Math.round(hoverRatio * safeSliderMax) : 0;

  return (
    <div
      className={`audio-player${playing ? " is-playing" : ""}${
        isDragging ? " is-scrubbing" : ""
      }`}
      role="region"
      aria-label={s.playerLabel}
    >
      {micSrc && (
        <audio
          ref={micRef}
          src={micSrc}
          preload="metadata"
          onLoadedMetadata={() => handleTrackReady("mic")}
          onCanPlay={() => handleTrackReady("mic")}
          onTimeUpdate={() => handleTimeUpdate("mic")}
          onEnded={handleTrackEnded}
          onError={() => handleTrackError("mic")}
        />
      )}
      {sysSrc && (
        <audio
          ref={sysRef}
          src={sysSrc}
          preload="metadata"
          onLoadedMetadata={() => handleTrackReady("sys")}
          onCanPlay={() => handleTrackReady("sys")}
          onTimeUpdate={() => handleTimeUpdate("sys")}
          onEnded={handleTrackEnded}
          onError={() => handleTrackError("sys")}
        />
      )}

      <div className="audio-player__top">
        <div className="audio-player__transport">
          <button
            type="button"
            className="audio-player__play"
            aria-label={playing ? s.pause : s.play}
            title={playing ? s.pause : s.play}
            onClick={() => {
              if (playing) {
                pauseAll();
              } else {
                void playAll();
              }
            }}
          >
            <span className="audio-player__play-swap" aria-hidden="true">
              <span className="audio-player__play-icon">
                <IconPlay />
              </span>
              <span className="audio-player__pause-icon">
                <IconPause />
              </span>
            </span>
          </button>

          <span className="audio-player__time">
            <span className="audio-player__time-cur">{formatMmSs(currentMs)}</span>
            <span className="audio-player__time-sep">/</span>
            <span className="audio-player__time-tot">
              {formatMmSs(effectiveDurationMs)}
            </span>
          </span>
        </div>

        <div className="audio-player__meta">
          <div className="audio-player__tracks">
            <button
              type="button"
              className={`audio-track-pill${
                !micMuted && audioTracks.microphone ? " is-on is-you" : ""
              }`}
              disabled={!audioTracks.microphone}
              data-track-ready={micReady ? "true" : "false"}
              aria-pressed={!micMuted}
              aria-label={
                micMuted ? s.unmuteTrack(s.trackYou) : s.muteTrack(s.trackYou)
              }
              title={
                micMuted ? s.unmuteTrack(s.trackYou) : s.muteTrack(s.trackYou)
              }
              onClick={() => setMicMuted((prev) => !prev)}
            >
              <TrackEqualizer
                live={playing && !micMuted && audioTracks.microphone && micReady}
                muted={micMuted || !audioTracks.microphone}
              />
              <span>{s.trackYou}</span>
            </button>

            <button
              type="button"
              className={`audio-track-pill${
                !sysMuted && audioTracks.system ? " is-on is-other" : ""
              }`}
              disabled={!audioTracks.system}
              data-track-ready={sysReady ? "true" : "false"}
              aria-pressed={!sysMuted}
              aria-label={
                sysMuted ? s.unmuteTrack(s.trackOther) : s.muteTrack(s.trackOther)
              }
              title={
                sysMuted ? s.unmuteTrack(s.trackOther) : s.muteTrack(s.trackOther)
              }
              onClick={() => setSysMuted((prev) => !prev)}
            >
              <TrackEqualizer
                live={playing && !sysMuted && audioTracks.system && sysReady}
                muted={sysMuted || !audioTracks.system}
              />
              <span>{s.trackOther}</span>
            </button>
          </div>

          <button
            type="button"
            className={`audio-player__speed${speed !== 1 ? " is-boosted" : ""}`}
            aria-label={s.speedLabel}
            title={s.speedLabel}
            onClick={() =>
              setSpeedIdx((i) => {
                const next = (i + 1) % SPEEDS.length;
                writeSavedSpeedIdx(next);
                return next;
              })
            }
          >
            {speed}×
          </button>
        </div>
      </div>

      <div className="audio-wave-wrap">
        <div
          ref={waveRef}
          className="audio-wave"
          role="slider"
          tabIndex={0}
          aria-label={s.playerLabel}
          aria-valuemin={0}
          aria-valuemax={safeSliderMax}
          aria-valuenow={Math.round(currentMs)}
          aria-valuetext={formatMmSs(currentMs)}
          style={{ "--playhead-pct": `${progressPct.toFixed(3)}%` } as React.CSSProperties}
          onPointerDown={handleWavePointerDown}
          onPointerMove={handleWavePointerMove}
          onPointerUp={handleWavePointerUp}
          onPointerCancel={handleWavePointerUp}
          onPointerLeave={() => {
            if (!draggingRef.current) setHoverRatio(null);
          }}
          onKeyDown={handleWaveKeyDown}
        >
          <div className="audio-wave__bars" aria-hidden="true">
            {waveBars.map((bar, i) => {
              const played =
                i < playheadIdx ||
                (i === playheadIdx && progressRatio > 0);
              const muted =
                (bar.speaker === "you" && (!audioTracks.microphone || micMuted)) ||
                (bar.speaker === "other" && (!audioTracks.system || sysMuted));
              const nearHead = playing && Math.abs(i - playheadIdx) <= 2;
              const inHoverRange =
                hoverBarIdx !== null &&
                ((hoverBarIdx >= playheadIdx && i > playheadIdx && i <= hoverBarIdx) ||
                  (hoverBarIdx < playheadIdx && i >= hoverBarIdx && i < playheadIdx));

              return (
                <span
                  key={i}
                  className={[
                    "audio-wave__bar",
                    `is-${bar.speaker}`,
                    played ? "is-played" : "",
                    muted ? "is-muted" : "",
                    nearHead ? "is-near-head" : "",
                    inHoverRange ? "is-hover-range" : "",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  style={{
                    height: `${bar.height}%`,
                    animationDelay: nearHead ? `${(i % 4) * 90}ms` : undefined,
                  }}
                />
              );
            })}
          </div>

          <span
            ref={headRef}
            className="audio-wave__head"
            style={{ left: `${progressPct.toFixed(3)}%` }}
            aria-hidden="true"
          />

          {hoverPct !== null && (
            <>
              <span
                className="audio-wave__hover"
                style={{ left: `${hoverPct.toFixed(3)}%` }}
                aria-hidden="true"
              />
              <span
                className="audio-wave__tooltip"
                style={{
                  left: `clamp(26px, ${hoverPct.toFixed(2)}%, calc(100% - 26px))`,
                }}
                aria-hidden="true"
              >
                {hoverSpeaker !== "neutral" && (
                  <span className={`audio-wave__tooltip-dot is-${hoverSpeaker}`} />
                )}
                <span>{formatMmSs(hoverMs)}</span>
              </span>
            </>
          )}
        </div>

        <div className="audio-wave__shots-layer">
          {screenshots
            .filter((shot) => shot.status === "promoted" || shot.pinned)
            .map((shot) => {
              const pct =
                effectiveDurationMs > 0
                  ? Math.min(99, Math.max(1, (shot.timestamp_ms / effectiveDurationMs) * 100))
                  : 50;
              const thumbUrl = screenshotImageUrl(
                audioBaseUrl,
                conversationId,
                shot.relative_path,
              );
              const isManualOrMarked =
                shot.trigger === "manual" ||
                shot.pinned ||
                shot.annotations.items.length > 0;
              const shotLabel = s.shotTickLabel(
                formatMmSs(shot.timestamp_ms),
                shot.window_title,
              );
              return (
                <button
                  key={shot.id}
                  type="button"
                  className={`audio-wave__shot-tick${isManualOrMarked ? " is-manual" : ""}`}
                  style={{ left: `${pct.toFixed(3)}%` }}
                  aria-label={shotLabel}
                  title={`${formatMmSs(shot.timestamp_ms)}${shot.window_title ? ` · ${shot.window_title}` : ""}`}
                  onPointerDown={(e) => {
                    e.stopPropagation();
                  }}
                  onMouseEnter={(e) => {
                    if (!thumbUrl) return;
                    const rect = e.currentTarget.getBoundingClientRect();
                    const previewW = 154;
                    const previewH = 110;
                    const centerX = rect.left + rect.width / 2;
                    const left = Math.max(
                      8,
                      Math.min(
                        centerX - previewW / 2,
                        window.innerWidth - previewW - 8,
                      ),
                    );
                    const placeBelow = rect.top < previewH + 12;
                    setHoveredShot({
                      id: shot.id,
                      url: thumbUrl,
                      timestampMs: shot.timestamp_ms,
                      left,
                      ...(placeBelow
                        ? { top: rect.bottom + 8 }
                        : { bottom: window.innerHeight - rect.top + 8 }),
                    });
                  }}
                  onMouseLeave={() =>
                    setHoveredShot((cur) => (cur?.id === shot.id ? null : cur))
                  }
                  onBlur={() =>
                    setHoveredShot((cur) => (cur?.id === shot.id ? null : cur))
                  }
                  onClick={(e) => {
                    e.stopPropagation();
                    setHoveredShot(null);
                    onSelectScreenshot?.(shot);
                  }}
                />
              );
            })}
        </div>
      </div>

      {hoveredShot &&
        typeof document !== "undefined" &&
        createPortal(
          <span
            className="audio-wave__shot-preview"
            aria-hidden="true"
            style={{
              left: `${hoveredShot.left}px`,
              top: hoveredShot.top !== undefined ? `${hoveredShot.top}px` : undefined,
              bottom:
                hoveredShot.bottom !== undefined
                  ? `${hoveredShot.bottom}px`
                  : undefined,
            }}
          >
            <img src={hoveredShot.url} alt="" />
            <span>{formatMmSs(hoveredShot.timestampMs)}</span>
          </span>,
          document.body,
        )}

      {(micError || sysError) && (
        <span className="audio-player__err" role="status">
          {s.audioUnavailable}
        </span>
      )}
    </div>
  );
}
