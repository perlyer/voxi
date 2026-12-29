import { useCallback, useEffect, useRef, useState, type RefObject } from "react";

import { audioTrackUrl, type AudioTracksAvailability } from "../../model";
import {
  createSilentWavBlobUrl,
  LONG_CALL_RESUME_MIN_MS,
  playElementsGuarded,
  readSavedPositionMs,
  readSavedSpeedIdx,
  SPEEDS,
  writeSavedPositionMs,
  writeSavedSpeedIdx,
} from "./waveform";

export interface SeekRequest {
  ms: number;
  autoplay: boolean;
  seq: number;
}

export interface UseDualTrackAudioOptions {
  conversationId: string;
  audioBaseUrl: string | null;
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  seekRequest: SeekRequest | null;
  isDemo: boolean;
  keyboardEnabled: boolean;
  onTimeChange?: (ms: number, playing: boolean) => void;
  waveRef: RefObject<HTMLDivElement>;
  headRef: RefObject<HTMLSpanElement>;
  draggingRef: RefObject<boolean>;
  onResetUi: () => void;
}

export function useDualTrackAudio({
  conversationId,
  audioBaseUrl,
  audioTracks,
  durationMs,
  seekRequest,
  isDemo,
  keyboardEnabled,
  onTimeChange,
  waveRef,
  headRef,
  draggingRef,
  onResetUi,
}: UseDualTrackAudioOptions) {
  const micRef = useRef<HTMLAudioElement>(null);
  const sysRef = useRef<HTMLAudioElement>(null);
  const lastRafCommitRef = useRef(0);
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
  const [speedIdx, setSpeedIdx] = useState(readSavedSpeedIdx);
  const [micReady, setMicReady] = useState(!audioTracks.microphone);
  const [sysReady, setSysReady] = useState(!audioTracks.system);
  const [micError, setMicError] = useState(false);
  const [sysError, setSysError] = useState(false);
  const [demoBlobUrl, setDemoBlobUrl] = useState<string | null>(null);

  const speed = SPEEDS[speedIdx];
  const isCurrentToken = useCallback((token: number) => playTokenRef.current === token, []);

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
    const anyPlayed = await playElementsGuarded(els, token, isCurrentToken);
    if (anyPlayed === null) return;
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
    isCurrentToken,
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
        const anyPlayed = await playElementsGuarded(els, token, isCurrentToken);
        if (anyPlayed === null) return;
        setPlaying(anyPlayed);
      }
    },
    [durationMs, mediaDurationMs, getActiveElements, speed, isCurrentToken],
  );

  const cycleSpeed = useCallback(() => {
    setSpeedIdx((i) => {
      const next = (i + 1) % SPEEDS.length;
      writeSavedSpeedIdx(next);
      return next;
    });
  }, []);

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
    onResetUi();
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
    onResetUi,
    seekRequest,
  ]);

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

  const shortcutRef = useRef({ playing, currentMs, playAll, pauseAll, seekTo });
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
  }, [
    playing,
    masterTrack,
    audioTracks.microphone,
    audioTracks.system,
    micError,
    sysError,
    draggingRef,
    headRef,
    waveRef,
  ]);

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

  return {
    micRef,
    sysRef,
    micSrc,
    sysSrc,
    playing,
    currentMs,
    setCurrentMs,
    effectiveDurationMs,
    micMuted,
    setMicMuted,
    sysMuted,
    setSysMuted,
    speed,
    cycleSpeed,
    micReady,
    sysReady,
    micError,
    sysError,
    getActiveElements,
    playAll,
    pauseAll,
    seekTo,
    handleTimeUpdate,
    handleTrackReady,
    handleTrackError,
    handleTrackEnded,
  };
}
