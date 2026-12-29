import type { MutableRefObject, RefObject } from "react";

import type { UiStrings } from "../../i18n";
import { formatMmSs, screenshotImageUrl, type ScreenshotEntry } from "../../model";
import { MAX_ZOOM, MIN_ZOOM, ZOOM_STEP } from "./geometry";

export function appendScreenshotQueryParam(
  url: string | undefined,
  key: string,
  value: string,
): string | undefined {
  if (!url || url.startsWith("data:") || url.startsWith("blob:")) {
    return url;
  }
  const sep = url.includes("?") ? "&" : "?";
  return `${url}${sep}${encodeURIComponent(key)}=${encodeURIComponent(value)}`;
}

export function screenshotAnnotationRevision(
  shot: Pick<ScreenshotEntry, "annotations">,
): string | null {
  const items = shot.annotations?.items;
  if (!items || items.length === 0) return null;
  let redactions = 0;
  for (const item of items) {
    if (item.kind === "redact") redactions += 1;
  }
  const serialized = JSON.stringify(items);
  let hash = 0x811c9dc5;
  for (let i = 0; i < serialized.length; i += 1) {
    hash ^= serialized.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return `${items.length}-${redactions}-${(hash >>> 0).toString(36)}`;
}

export function screenshotThumbnailUrl(
  audioBaseUrl: string | null,
  conversationId: string,
  shot: Pick<ScreenshotEntry, "relative_path" | "annotations">,
): string | undefined {
  const base = screenshotImageUrl(audioBaseUrl, conversationId, shot.relative_path);
  const rev = screenshotAnnotationRevision(shot);
  return rev ? appendScreenshotQueryParam(base, "v", rev) : base;
}

export interface AnnotatorZoomControlsProps {
  zoom: number;
  zoomRef: MutableRefObject<number>;
  applyZoom: (rawZoom: number) => void;
  s: Pick<
    UiStrings["transcript"],
    "annotatorZoomSlider" | "annotatorZoomOut" | "annotatorZoomReset" | "annotatorZoomIn"
  >;
}

export function AnnotatorZoomControls({
  zoom,
  zoomRef,
  applyZoom,
  s,
}: AnnotatorZoomControlsProps) {
  return (
    <div className="annotator-zoom" role="group" aria-label={s.annotatorZoomSlider}>
      <button
        type="button"
        className="annotator-zoom__btn"
        aria-label={s.annotatorZoomOut}
        title={s.annotatorZoomOut}
        disabled={zoom <= MIN_ZOOM}
        onClick={() => applyZoom(zoomRef.current / ZOOM_STEP)}
      >
        −
      </button>
      <input
        type="range"
        className="annotator-zoom__slider"
        min={100}
        max={500}
        step={10}
        value={Math.round(zoom * 100)}
        aria-label={s.annotatorZoomSlider}
        onChange={(e) => applyZoom(Number(e.target.value) / 100)}
      />
      <button
        type="button"
        className="annotator-zoom__pct"
        aria-label={s.annotatorZoomReset}
        title={s.annotatorZoomReset}
        disabled={zoom <= MIN_ZOOM}
        onClick={() => applyZoom(MIN_ZOOM)}
      >
        {Math.round(zoom * 100)}%
      </button>
      <button
        type="button"
        className="annotator-zoom__btn"
        aria-label={s.annotatorZoomIn}
        title={s.annotatorZoomIn}
        disabled={zoom >= MAX_ZOOM}
        onClick={() => applyZoom(zoomRef.current * ZOOM_STEP)}
      >
        +
      </button>
    </div>
  );
}

export interface AnnotatorFooterProps {
  navList: readonly ScreenshotEntry[] | null;
  activeScreenshotId: string;
  activeThumbRef: RefObject<HTMLButtonElement>;
  audioBaseUrl: string | null;
  conversationId: string;
  caption: string;
  quickMode: boolean;
  saving: boolean;
  s: UiStrings["transcript"];
  onNavigate: (screenshotId: string) => void;
  onCaptionChange: (value: string) => void;
  onSave: () => void;
}

export function AnnotatorFooter({
  navList,
  activeScreenshotId,
  activeThumbRef,
  audioBaseUrl,
  conversationId,
  caption,
  quickMode,
  saving,
  s,
  onNavigate,
  onCaptionChange,
  onSave,
}: AnnotatorFooterProps) {
  return (
    <>
      {navList && (
        <div
          className="annotator-strip"
          role="listbox"
          aria-label={s.annotatorFilmstripLabel}
        >
          {navList.map((entry) => {
            const isActive = entry.id === activeScreenshotId;
            const thumbUrl = screenshotThumbnailUrl(
              audioBaseUrl,
              conversationId,
              entry,
            );
            return (
              <button
                key={entry.id}
                ref={isActive ? activeThumbRef : undefined}
                type="button"
                role="option"
                aria-selected={isActive}
                className={`annotator-strip__item${isActive ? " is-active" : ""}`}
                title={
                  entry.caption ||
                  [entry.app_name, entry.window_title].filter(Boolean).join(" — ") ||
                  formatMmSs(entry.timestamp_ms)
                }
                onClick={() => onNavigate(entry.id)}
              >
                {thumbUrl && (
                  <img
                    src={thumbUrl}
                    alt={entry.caption || entry.window_title || formatMmSs(entry.timestamp_ms)}
                    width={96}
                    height={54}
                    loading="lazy"
                    draggable={false}
                  />
                )}
                <span className="annotator-strip__ts">
                  {formatMmSs(entry.timestamp_ms)}
                </span>
              </button>
            );
          })}
        </div>
      )}

      <footer className="annotator-foot">
        <input
          type="text"
          className="annotator-caption"
          aria-label={s.annotatorCaptionLabel}
          value={caption}
          placeholder={s.annotatorCaptionPlaceholder}
          onChange={(e) => onCaptionChange(e.target.value)}
        />
        {quickMode && (
          <span className="annotator-quick-hint">{s.annotatorQuickHint}</span>
        )}
        <div className="annotator-foot__btns">
          <button
            type="button"
            className="btn btn--primary btn--compact"
            disabled={saving}
            onClick={onSave}
          >
            <span>{quickMode ? s.annotatorSaveClose : s.annotatorSave}</span>
          </button>
        </div>
      </footer>
    </>
  );
}
