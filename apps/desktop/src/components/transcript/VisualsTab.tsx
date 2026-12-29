import { useEffect, useState } from "react";

import type { UiStrings } from "../../i18n";
import {
  formatMmSs,
  type ScreenshotEntry,
  type ScreenshotStatus,
} from "../../model";
import { screenshotThumbnailUrl } from "../annotator/AnnotatorFooter";
import { IconCamera, IconCopy, IconPlay } from "../icons";
import { ScreenshotDeleteButton } from "./helpers";

export interface VisualsTabProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  promotedScreenshots: readonly ScreenshotEntry[];
  filmstripScreenshots: readonly ScreenshotEntry[];
  hasAudio: boolean;
  s: UiStrings["transcript"];
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
  onSelectScreenshot: (screenshotId: string) => void;
  onTriggerAudioSeek: (ms: number, autoplay: boolean) => void;
  onCopyScreenshotImage?: (screenshotId: string) => void;
  onSetScreenshotStatus?: (screenshotId: string, status: ScreenshotStatus) => void;
  onDeleteScreenshot?: (screenshotId: string) => void;
}

export function VisualsTab({
  conversationId,
  audioBaseUrl,
  promotedScreenshots,
  filmstripScreenshots,
  hasAudio,
  s,
  onOpenSettings,
  onSelectScreenshot,
  onTriggerAudioSeek,
  onCopyScreenshotImage,
  onSetScreenshotStatus,
  onDeleteScreenshot,
}: VisualsTabProps) {
  const [armedDeleteShotId, setArmedDeleteShotId] = useState<string | null>(null);
  const [filmstripExpanded, setFilmstripExpanded] = useState(false);

  useEffect(() => {
    if (!armedDeleteShotId) return;
    const timer = window.setTimeout(() => {
      setArmedDeleteShotId(null);
    }, 3200);
    return () => window.clearTimeout(timer);
  }, [armedDeleteShotId]);

  const handleDeleteScreenshotClick = (shotId: string) => {
    if (!onDeleteScreenshot) return;
    if (armedDeleteShotId !== shotId) {
      setArmedDeleteShotId(shotId);
      return;
    }
    setArmedDeleteShotId(null);
    onDeleteScreenshot(shotId);
  };

  return (
    <div className="visuals-panel">
      {promotedScreenshots.length === 0 ? (
        <div className="visuals-empty">
          <div className="visuals-empty__icon" aria-hidden="true">
            <IconCamera />
          </div>
          <p className="visuals-empty__title">{s.visualsEmpty}</p>
          <p className="visuals-empty__hint">{s.visualsEmptyHint}</p>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={() => onOpenSettings("screen")}
          >
            <span>{s.visualsConfigureBtn}</span>
          </button>
        </div>
      ) : (
        <div className="visuals-grid">
          {promotedScreenshots.map((shot) => {
            const url = conversationId
              ? screenshotThumbnailUrl(audioBaseUrl, conversationId, shot)
              : undefined;
            return (
              <article key={shot.id} className="visual-card">
                <button
                  type="button"
                  className="visual-card__thumb"
                  onClick={() => onSelectScreenshot(shot.id)}
                >
                  {url && (
                    <img
                      src={url}
                      alt={shot.caption || shot.window_title || "Screenshot"}
                      width={320}
                      height={180}
                      loading="lazy"
                    />
                  )}
                  <span className="visual-card__ts">{formatMmSs(shot.timestamp_ms)}</span>
                </button>
                <div className="visual-card__body">
                  <div className="visual-card__tags">
                    <span className="visual-card__tag">
                      {shot.trigger === "manual"
                        ? s.visualsManual
                        : shot.pinned
                          ? s.visualsPinned
                          : s.visualsAuto}
                    </span>
                    {shot.annotations.items.length > 0 && (
                      <span className="visual-card__tag is-accent">
                        {s.visualsAnnotationsCount(shot.annotations.items.length)}
                      </span>
                    )}
                  </div>
                  {(shot.app_name || shot.window_title) && (
                    <p className="visual-card__window">
                      {[shot.app_name, shot.window_title].filter(Boolean).join(" — ")}
                    </p>
                  )}
                  {shot.caption && <p className="visual-card__caption">{shot.caption}</p>}
                  <div className="visual-card__actions">
                    {hasAudio && (
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => onTriggerAudioSeek(shot.timestamp_ms, true)}
                      >
                        <IconPlay />
                        <span>{formatMmSs(shot.timestamp_ms)}</span>
                      </button>
                    )}
                    {onCopyScreenshotImage && (
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        title={s.annotatorCopyImage}
                        aria-label={s.annotatorCopyImage}
                        onClick={() => onCopyScreenshotImage(shot.id)}
                      >
                        <IconCopy />
                      </button>
                    )}
                    {onSetScreenshotStatus && (
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        onClick={() => onSetScreenshotStatus(shot.id, "filmstrip")}
                      >
                        <span>{s.visualsDismiss}</span>
                      </button>
                    )}
                    {onDeleteScreenshot && (
                      <ScreenshotDeleteButton
                        armed={armedDeleteShotId === shot.id}
                        deleteLabel={s.visualsDelete}
                        confirmLabel={s.visualsDeleteConfirm}
                        onClick={() => handleDeleteScreenshotClick(shot.id)}
                      />
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}

      {filmstripScreenshots.length > 0 && (
        <section className="filmstrip-section">
          <button
            type="button"
            className="filmstrip-toggle"
            aria-expanded={filmstripExpanded}
            onClick={() => setFilmstripExpanded((v) => !v)}
          >
            <span>{s.filmstripTitle(filmstripScreenshots.length)}</span>
            <span>{filmstripExpanded ? "▾" : "▸"}</span>
          </button>
          {filmstripExpanded && (
            <div className="filmstrip-strip">
              {filmstripScreenshots.map((shot) => {
                const url = conversationId
                  ? screenshotThumbnailUrl(audioBaseUrl, conversationId, shot)
                  : undefined;
                return (
                  <div key={shot.id} className="filmstrip-card">
                    <button
                      type="button"
                      className="filmstrip-card__thumb"
                      onClick={() => onSelectScreenshot(shot.id)}
                    >
                      {url && (
                        <img
                          src={url}
                          alt={shot.window_title || "Filmstrip frame"}
                          width={160}
                          height={90}
                          loading="lazy"
                        />
                      )}
                      <span>{formatMmSs(shot.timestamp_ms)}</span>
                    </button>
                    <div className="filmstrip-card__actions">
                      {onSetScreenshotStatus && (
                        <>
                          <button
                            type="button"
                            className="btn btn--primary btn--compact"
                            onClick={() => onSetScreenshotStatus(shot.id, "promoted")}
                          >
                            <span>{s.visualsPromote}</span>
                          </button>
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            onClick={() => onSetScreenshotStatus(shot.id, "dismissed")}
                          >
                            <span>{s.visualsDismiss}</span>
                          </button>
                        </>
                      )}
                      {onDeleteScreenshot && (
                        <ScreenshotDeleteButton
                          armed={armedDeleteShotId === shot.id}
                          deleteLabel={s.visualsDelete}
                          confirmLabel={s.visualsDeleteConfirm}
                          onClick={() => handleDeleteScreenshotClick(shot.id)}
                        />
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
