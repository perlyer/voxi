import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";

import { getDemoPreset } from "../demo";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type AudioTracksAvailability,
  type ScreenshotEntry,
  type TranscriptTurn,
} from "../model";
import { useDualTrackAudio, type SeekRequest } from "./audio/useDualTrackAudio";
import { WaveformCanvas, type HoveredShotState } from "./audio/WaveformCanvas";
import { buildWaveformBars, TrackEqualizer, WAVE_BAR_COUNT } from "./audio/waveform";
import { IconPause, IconPlay } from "./icons";

export type { SeekRequest };

export interface AudioPlayerProps {
  conversationId: string;
  audioBaseUrl: string | null;
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  turns?: readonly TranscriptTurn[];
  screenshots?: readonly ScreenshotEntry[];
  userNotes?: string;
  seekRequest: SeekRequest | null;
  uiLanguage?: string;
  keyboardEnabled?: boolean;
  onTimeChange?: (ms: number, playing: boolean) => void;
  onSelectScreenshot?: (screenshot: ScreenshotEntry) => void;
}

export function AudioPlayer({
  conversationId,
  audioBaseUrl,
  audioTracks,
  durationMs,
  turns = [],
  screenshots = [],
  userNotes = "",
  seekRequest,
  uiLanguage,
  keyboardEnabled = true,
  onTimeChange,
  onSelectScreenshot,
}: AudioPlayerProps) {
  const s = getStrings(uiLanguage).transcript;
  const isDemo = getDemoPreset() !== null;
  const waveRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLSpanElement>(null);
  const draggingRef = useRef(false);

  const [hoveredShot, setHoveredShot] = useState<HoveredShotState | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const [hoverRatio, setHoverRatio] = useState<number | null>(null);

  const handleResetUi = useCallback(() => {
    setHoverRatio(null);
    setIsDragging(false);
    draggingRef.current = false;
  }, []);

  const audio = useDualTrackAudio({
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
    onResetUi: handleResetUi,
  });

  const safeSliderMax = Math.max(1000, audio.effectiveDurationMs);
  const progressRatio =
    audio.effectiveDurationMs > 0
      ? Math.max(0, Math.min(1, audio.currentMs / audio.effectiveDurationMs))
      : 0;
  const progressPct = progressRatio * 100;
  const playheadIdx = Math.min(
    WAVE_BAR_COUNT - 1,
    Math.floor(progressRatio * WAVE_BAR_COUNT),
  );

  const waveBars = useMemo(
    () => buildWaveformBars(turns, audio.effectiveDurationMs, conversationId, isDemo),
    [turns, audio.effectiveDurationMs, conversationId, isDemo],
  );

  const visibleShots = useMemo(
    () => screenshots.filter((shot) => shot.status === "promoted" || shot.pinned),
    [screenshots],
  );

  const bookmarks = useMemo(() => {
    if (!userNotes) return [];
    const re = /^\s*(?:[-*+]\s+)?\[(\d{1,2}):(\d{2})(?::(\d{2}))?\]\s*(.*)$/;
    const out: Array<{ timestampMs: number; label: string }> = [];
    for (const line of userNotes.split(/\r?\n/)) {
      const m = re.exec(line);
      if (!m) continue;
      const a = Number(m[1]);
      const b = Number(m[2]);
      const c = m[3] !== undefined ? Number(m[3]) : null;
      const totalSec = c !== null ? a * 3600 + b * 60 + c : a * 60 + b;
      if (!Number.isFinite(totalSec) || totalSec < 0) continue;
      out.push({ timestampMs: totalSec * 1000, label: (m[4] ?? "").trim() });
    }
    return out;
  }, [userNotes]);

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
    void audio.seekTo(Math.round(ratio * safeSliderMax), audio.playing);
  };

  const handleWavePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const ratio = ratioFromClientX(e.clientX);
    setHoverRatio(ratio);
    if (draggingRef.current) {
      const total = audio.effectiveDurationMs;
      const rawMs = Math.round(ratio * safeSliderMax);
      const clampedMs = Math.max(0, total > 0 ? Math.min(rawMs, total) : rawMs);
      audio.setCurrentMs(clampedMs);
      const sec = clampedMs / 1000;
      for (const el of audio.getActiveElements()) {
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
      void audio.seekTo(audio.currentMs - 5_000, audio.playing);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      void audio.seekTo(audio.currentMs + 5_000, audio.playing);
    } else if (e.key === "Home") {
      e.preventDefault();
      e.stopPropagation();
      void audio.seekTo(0, audio.playing);
    } else if (e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      void audio.seekTo(safeSliderMax, audio.playing);
    } else if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      if (audio.playing) {
        audio.pauseAll();
      } else {
        void audio.playAll();
      }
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
      className={`audio-player${audio.playing ? " is-playing" : ""}${
        isDragging ? " is-scrubbing" : ""
      }`}
      role="region"
      aria-label={s.playerLabel}
    >
      {audio.micSrc && (
        <audio
          ref={audio.micRef}
          src={audio.micSrc}
          preload="metadata"
          onLoadedMetadata={() => audio.handleTrackReady("mic")}
          onCanPlay={() => audio.handleTrackReady("mic")}
          onTimeUpdate={() => audio.handleTimeUpdate("mic")}
          onEnded={audio.handleTrackEnded}
          onError={() => audio.handleTrackError("mic")}
        />
      )}
      {audio.sysSrc && (
        <audio
          ref={audio.sysRef}
          src={audio.sysSrc}
          preload="metadata"
          onLoadedMetadata={() => audio.handleTrackReady("sys")}
          onCanPlay={() => audio.handleTrackReady("sys")}
          onTimeUpdate={() => audio.handleTimeUpdate("sys")}
          onEnded={audio.handleTrackEnded}
          onError={() => audio.handleTrackError("sys")}
        />
      )}

      <div className="audio-player__top">
        <div className="audio-player__transport">
          <button
            type="button"
            className="audio-player__play"
            aria-label={audio.playing ? s.pause : s.play}
            title={audio.playing ? s.pause : s.play}
            onClick={() => {
              if (audio.playing) {
                audio.pauseAll();
              } else {
                void audio.playAll();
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
            <span className="audio-player__time-cur">{formatMmSs(audio.currentMs)}</span>
            <span className="audio-player__time-sep">/</span>
            <span className="audio-player__time-tot">
              {formatMmSs(audio.effectiveDurationMs)}
            </span>
          </span>
        </div>

        <div className="audio-player__meta">
          <div className="audio-player__tracks">
            <button
              type="button"
              className={`audio-track-pill${
                !audio.micMuted && audioTracks.microphone ? " is-on is-you" : ""
              }`}
              disabled={!audioTracks.microphone}
              data-track-ready={audio.micReady ? "true" : "false"}
              aria-pressed={!audio.micMuted}
              aria-label={
                audio.micMuted ? s.unmuteTrack(s.trackYou) : s.muteTrack(s.trackYou)
              }
              title={
                audio.micMuted ? s.unmuteTrack(s.trackYou) : s.muteTrack(s.trackYou)
              }
              onClick={() => audio.setMicMuted((prev) => !prev)}
            >
              <TrackEqualizer
                live={audio.playing && !audio.micMuted && audioTracks.microphone && audio.micReady}
                muted={audio.micMuted || !audioTracks.microphone}
              />
              <span>{s.trackYou}</span>
            </button>

            <button
              type="button"
              className={`audio-track-pill${
                !audio.sysMuted && audioTracks.system ? " is-on is-other" : ""
              }`}
              disabled={!audioTracks.system}
              data-track-ready={audio.sysReady ? "true" : "false"}
              aria-pressed={!audio.sysMuted}
              aria-label={
                audio.sysMuted ? s.unmuteTrack(s.trackOther) : s.muteTrack(s.trackOther)
              }
              title={
                audio.sysMuted ? s.unmuteTrack(s.trackOther) : s.muteTrack(s.trackOther)
              }
              onClick={() => audio.setSysMuted((prev) => !prev)}
            >
              <TrackEqualizer
                live={audio.playing && !audio.sysMuted && audioTracks.system && audio.sysReady}
                muted={audio.sysMuted || !audioTracks.system}
              />
              <span>{s.trackOther}</span>
            </button>
          </div>

          <button
            type="button"
            className={`audio-player__speed${audio.speed !== 1 ? " is-boosted" : ""}`}
            aria-label={s.speedLabel}
            title={s.speedLabel}
            onClick={audio.cycleSpeed}
          >
            {audio.speed}×
          </button>
        </div>
      </div>

      <WaveformCanvas
        waveRef={waveRef}
        headRef={headRef}
        draggingRef={draggingRef}
        s={s}
        effectiveDurationMs={audio.effectiveDurationMs}
        safeSliderMax={safeSliderMax}
        currentMs={audio.currentMs}
        progressPct={progressPct}
        progressRatio={progressRatio}
        waveBars={waveBars}
        playheadIdx={playheadIdx}
        playing={audio.playing}
        audioTracks={audioTracks}
        micMuted={audio.micMuted}
        sysMuted={audio.sysMuted}
        hoverPct={hoverPct}
        hoverBarIdx={hoverBarIdx}
        hoverMs={hoverMs}
        hoverSpeaker={hoverSpeaker}
        visibleShots={visibleShots}
        bookmarks={bookmarks}
        conversationId={conversationId}
        audioBaseUrl={audioBaseUrl}
        hoveredShot={hoveredShot}
        setHoverRatio={setHoverRatio}
        setHoveredShot={setHoveredShot}
        handleWavePointerDown={handleWavePointerDown}
        handleWavePointerMove={handleWavePointerMove}
        handleWavePointerUp={handleWavePointerUp}
        handleWaveKeyDown={handleWaveKeyDown}
        onSelectScreenshot={onSelectScreenshot}
        onSeekBookmark={(ms) => void audio.seekTo(ms, true)}
      />

      {(audio.micError || audio.sysError) && (
        <span className="audio-player__err" role="status">
          {s.audioUnavailable}
        </span>
      )}
    </div>
  );
}
