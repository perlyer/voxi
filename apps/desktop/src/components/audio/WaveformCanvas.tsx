import type {
  CSSProperties,
  KeyboardEvent as ReactKeyboardEvent,
  MutableRefObject,
  PointerEvent as ReactPointerEvent,
  RefObject,
  Dispatch,
  SetStateAction,
} from "react";
import { createPortal } from "react-dom";

import type { UiStrings } from "../../i18n";
import {
  formatMmSs,
  type AudioTracksAvailability,
  type ScreenshotEntry,
} from "../../model";
import { screenshotThumbnailUrl } from "../annotator/AnnotatorFooter";
import type { WaveBar } from "./waveform";

export interface HoveredShotState {
  id: string;
  url: string;
  timestampMs: number;
  left: number;
  top?: number;
  bottom?: number;
}

export interface WaveformCanvasProps {
  waveRef: RefObject<HTMLDivElement>;
  headRef: RefObject<HTMLSpanElement>;
  draggingRef: MutableRefObject<boolean>;
  s: UiStrings["transcript"];
  effectiveDurationMs: number;
  safeSliderMax: number;
  currentMs: number;
  progressPct: number;
  progressRatio: number;
  waveBars: readonly WaveBar[];
  playheadIdx: number;
  playing: boolean;
  audioTracks: AudioTracksAvailability;
  micMuted: boolean;
  sysMuted: boolean;
  hoverPct: number | null;
  hoverBarIdx: number | null;
  hoverMs: number;
  hoverSpeaker: "you" | "other" | "neutral";
  visibleShots: readonly ScreenshotEntry[];
  bookmarks?: ReadonlyArray<{ timestampMs: number; label: string }>;
  conversationId: string;
  audioBaseUrl: string | null;
  hoveredShot: HoveredShotState | null;
  setHoverRatio: Dispatch<SetStateAction<number | null>>;
  setHoveredShot: Dispatch<SetStateAction<HoveredShotState | null>>;
  handleWavePointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void;
  handleWavePointerMove: (e: ReactPointerEvent<HTMLDivElement>) => void;
  handleWavePointerUp: (e: ReactPointerEvent<HTMLDivElement>) => void;
  handleWaveKeyDown: (e: ReactKeyboardEvent<HTMLDivElement>) => void;
  onSelectScreenshot?: (shot: ScreenshotEntry) => void;
  onSeekBookmark?: (timestampMs: number) => void;
}

export function WaveformCanvas({
  waveRef,
  headRef,
  draggingRef,
  s,
  effectiveDurationMs,
  safeSliderMax,
  currentMs,
  progressPct,
  progressRatio,
  waveBars,
  playheadIdx,
  playing,
  audioTracks,
  micMuted,
  sysMuted,
  hoverPct,
  hoverBarIdx,
  hoverMs,
  hoverSpeaker,
  visibleShots,
  bookmarks = [],
  conversationId,
  audioBaseUrl,
  hoveredShot,
  setHoverRatio,
  setHoveredShot,
  handleWavePointerDown,
  handleWavePointerMove,
  handleWavePointerUp,
  handleWaveKeyDown,
  onSelectScreenshot,
  onSeekBookmark,
}: WaveformCanvasProps) {
  return (
    <>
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
          style={{ "--playhead-pct": `${progressPct.toFixed(3)}%` } as CSSProperties}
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
          {visibleShots.map((shot) => {
              const pct =
                effectiveDurationMs > 0
                  ? Math.min(99, Math.max(1, (shot.timestamp_ms / effectiveDurationMs) * 100))
                  : 50;
              const thumbUrl = screenshotThumbnailUrl(
                audioBaseUrl,
                conversationId,
                shot,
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
          {bookmarks.map((bm, idx) => {
            const pct =
              effectiveDurationMs > 0
                ? Math.min(99, Math.max(1, (bm.timestampMs / effectiveDurationMs) * 100))
                : 0;
            const time = formatMmSs(bm.timestampMs);
            const label = s.bookmarkMarkerLabel(time, bm.label);
            return (
              <button
                key={`bm-${bm.timestampMs}-${idx}`}
                type="button"
                className="audio-wave__bookmark-tick"
                style={{ left: `${pct.toFixed(3)}%` }}
                aria-label={label}
                title={label}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onSeekBookmark?.(bm.timestampMs);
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
    </>
  );
}
